//! 不可变文件快照。同一目录的前缀只保留一次，扫描结果按读取顺序紧凑存放。
//! 搜索先沿用现版候选顺序截取 100 个，再按标题、完整路径和使用信息精排。
use super::{
    now, path_hit, pinyin, rank, Category, FileIndex, Hit, Path, Ticket, Usage, FILE_IGNORE_DIRS,
    FILE_MAX_DEPTH, FILE_MAX_ENTRIES,
};
use crate::launcher::score_fields;
use std::{cmp::Reverse, collections::BinaryHeap};

#[derive(Default)]
pub(super) struct Files {
    parents: Vec<Box<str>>,
    text: String,
    entries: Vec<Entry>,
}

struct Entry {
    parent: u32,
    start: u32,
    original: u16,
    folded: u16,
    phonetic: u16,
    folder: bool,
}

impl Files {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    fn append(&mut self, parent: u32, name: &str, folder: bool) {
        let lower = name.to_lowercase();
        let folded = if lower == name { "" } else { lower.as_str() };
        let py = if name.is_ascii() {
            String::new()
        } else {
            pinyin::pinyin_key(name)
        };
        // 对单条和总长度都作检查，偏移量只来自写入的 UTF-8 边界。
        let (Ok(original), Ok(folded_len), Ok(phonetic), Ok(start)) = (
            u16::try_from(name.len()),
            u16::try_from(folded.len()),
            u16::try_from(py.len()),
            u32::try_from(self.text.len()),
        ) else {
            return;
        };
        self.text.push_str(name);
        self.text.push_str(folded);
        self.text.push_str(&py);
        self.entries.push(Entry {
            parent,
            start,
            original,
            folded: folded_len,
            phonetic,
            folder,
        });
    }

    fn parts<'a>(&'a self, row: &Entry) -> (&'a str, &'a str, &'a str) {
        let (name, rest) = self.text[row.start as usize..].split_at(row.original as usize);
        let (lower, rest) = rest.split_at(row.folded as usize);
        (
            name,
            if lower.is_empty() { name } else { lower },
            &rest[..row.phonetic as usize],
        )
    }

    pub(super) fn scan(&mut self, dir: &Path, depth: u32) {
        if depth > FILE_MAX_DEPTH || self.len() >= FILE_MAX_ENTRIES {
            return;
        }
        let (Some(prefix), Ok(files)) = (dir.to_str(), std::fs::read_dir(dir)) else {
            return;
        };
        let mut parent = None;
        for file in files.flatten() {
            if self.len() >= FILE_MAX_ENTRIES {
                break;
            }
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') || FILE_IGNORE_DIRS.contains(&name) {
                continue;
            }
            let id = *parent.get_or_insert_with(|| {
                self.parents
                    .push(format!("{}/", prefix.trim_end_matches('/')).into_boxed_str());
                (self.parents.len() - 1) as u32
            });
            self.append(id, name, kind.is_dir());
            if kind.is_dir() {
                self.scan(&file.path(), depth + 1);
            }
        }
    }

    fn search(&self, q: &str, ticket: &Ticket, usage: &Usage, global: bool) -> Vec<Hit> {
        const MAX: usize = 100;
        let mut best = BinaryHeap::with_capacity(MAX);
        let mut path = String::new();
        let at = now();
        let ascii = q.is_ascii();
        for (i, entry) in self.entries.iter().enumerate() {
            if i % 128 == 0 && ticket.cancelled() {
                return vec![];
            }
            let (name, lower, py) = self.parts(entry);
            let Some(base) = rank::candidate(lower, py, q, ascii) else {
                continue;
            };
            path.clear();
            path.push_str(&self.parents[entry.parent as usize]);
            path.push_str(name);
            let (count, last) = usage.effective(&path);
            let boost = rank::frequency_score(count) + if entry.folder { 240 } else { 0 };
            let rank = base + boost + rank::recency_score(last / 3600, at / 3600);
            let mut item = (
                -rank,
                Reverse(count),
                Reverse(last),
                path.len(),
                path,
                i,
                boost,
            );
            if best.len() < MAX {
                best.push(item);
                path = String::new();
            } else {
                if let Some(mut worst) = best.peek_mut() {
                    if item < *worst {
                        std::mem::swap(&mut item, &mut *worst);
                    }
                }
                path = item.4;
            }
        }
        let mut rows = Vec::with_capacity(best.len());
        for (_, _, Reverse(last), _, path, i, boost) in best.into_sorted_vec() {
            if !global {
                rows.push((0, i, path));
                continue;
            }
            let (name, _, _) = self.parts(&self.entries[i]);
            let fuzzy = score_fields(name, &path, q);
            if fuzzy > 0 {
                let total = fuzzy + boost + rank::age_score((at - last) / 3600);
                rows.push((-total, i, path));
            }
        }
        if global {
            rows.sort_by_key(|v| v.0);
            rows.truncate(20);
        }
        rows.into_iter()
            .map(|(_, i, path)| {
                let entry = &self.entries[i];
                let kind = if entry.folder {
                    Category::Folder
                } else {
                    Category::File
                };
                path_hit(kind, self.parts(entry).0, &path)
            })
            .collect()
    }
}

impl FileIndex {
    pub fn files(&self, q: &str, ticket: &Ticket) -> Vec<Hit> {
        self.candidates(q, ticket, true)
    }
    pub(super) fn candidates(&self, q: &str, ticket: &Ticket, global: bool) -> Vec<Hit> {
        let docs = self.docs.read().unwrap().clone();
        let usage = self.usage.read().unwrap();
        docs.search(q, ticket, &usage, global)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_original_case_unicode_and_directory_once() {
        let mut docs = Files::default();
        docs.parents.push("/tmp/".into());
        for title in [
            "One.MD",
            "重庆银行.md",
            "项目笔记",
            "cafe\u{301}.txt",
            "README",
            "two.md",
            "İx.ABC-中文.txt",
            "Été",
            "K.swift",
            "ΟΔΟΣ",
        ] {
            docs.append(0, title, false);
            let (raw, folded, py) = docs.parts(docs.entries.last().unwrap());
            assert_eq!(raw, title);
            assert_eq!(folded, title.to_lowercase());
            assert_eq!(py, pinyin::pinyin_key(title));
        }
        let hits = docs.search("md", &Ticket::default(), &Usage::default(), true);
        assert!(hits.iter().any(|row| row.identity == "/tmp/One.MD"));
        assert_eq!(
            docs.search("xm", &Ticket::default(), &Usage::default(), true)[0].title,
            "项目笔记"
        );
        assert!(docs
            .search("ixin", &Ticket::default(), &Usage::default(), true)
            .is_empty());
    }

    #[test]
    fn applies_frequency_before_cutoff_and_preserves_path_order() {
        let mut docs = Files::default();
        docs.parents.push("/d/".into());
        for i in (0..160).rev() {
            docs.append(0, &format!("project{i:03}.md"), false);
        }
        let mut usage = Usage::default();
        usage.local.insert("/d/project153.md".into(), (99, 0));
        let ids: Vec<_> = docs
            .search("project", &Ticket::default(), &usage, true)
            .into_iter()
            .map(|row| row.title)
            .collect();
        assert_eq!(
            docs.search("project", &Ticket::default(), &usage, false)
                .len(),
            100
        );
        assert_eq!(ids.len(), 20);
        assert_eq!(ids[0], "project153.md");
        assert_eq!(ids[1], "project000.md");
        assert_eq!(ids[19], "project018.md");
    }
}
