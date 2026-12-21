//! 一次唤起内的全局搜索缓存。按最近使用顺序保留 16 个短查询。
//! 不持锁检索。隐藏、索引更新或剪贴板写入后，迟到的旧请求不能重新填充缓存。
use super::{Hit, Ticket};
use crate::runtime::lock_or_recover;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

#[derive(Default)]
pub(crate) struct Revision(AtomicU64);
impl Revision {
    pub fn read(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
    pub fn advance(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct Session(Mutex<Cache>);

#[derive(Default)]
struct Cache {
    epoch: u64,
    source: (u64, u64, bool),
    rows: Vec<(String, Vec<Hit>)>,
}

impl Session {
    pub fn clear(&self) {
        let mut cache = lock_or_recover(&self.0);
        cache.epoch = cache.epoch.wrapping_add(1);
        cache.rows.clear();
    }

    pub fn get_or_query(
        &self,
        text: &str,
        ticket: &Ticket,
        source: impl Fn() -> (u64, u64, bool),
        query: impl FnOnce() -> Vec<Hit>,
    ) -> Vec<Hit> {
        if text.len() > 1024 {
            return query();
        }
        let epoch = {
            let mut cache = lock_or_recover(&self.0);
            let snapshot = source();
            if cache.source != snapshot {
                cache.epoch = cache.epoch.wrapping_add(1);
                cache.source = snapshot;
                cache.rows.clear();
            }
            if let Some(i) = cache.rows.iter().position(|e| e.0 == text) {
                let hit = cache.rows.remove(i);
                let value = hit.1.clone();
                cache.rows.push(hit);
                return value;
            }
            cache.epoch
        };
        let value = query();
        let mut cache = lock_or_recover(&self.0);
        if !ticket.cancelled()
            && cache.epoch == epoch
            && cache.source == source()
            && !cache.rows.iter().any(|e| e.0 == text)
        {
            if cache.rows.len() == 16 {
                cache.rows.remove(0);
            }
            cache.rows.push((text.to_owned(), value.clone()));
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backspace_touches_only_the_current_session() {
        let s = Session::default();
        let version = || (2, 3, false);
        for i in 0..16 {
            s.get_or_query(&i.to_string(), &Ticket::new(), version, Vec::new);
        }
        s.get_or_query("0", &Ticket::new(), version, || panic!("删除回退应命中"));
        s.get_or_query("16", &Ticket::new(), version, Vec::new);
        s.get_or_query("0", &Ticket::new(), version, || {
            panic!("最近访问的条目仍然可用")
        });
        assert!(!s.0.lock().unwrap().rows.iter().any(|e| e.0 == "1"));
        s.clear();
        s.get_or_query("0", &Ticket::new(), version, || {
            s.clear();
            Vec::new()
        });
        assert!(s.0.lock().unwrap().rows.is_empty());
    }

    #[test]
    fn stale_queries_do_not_replace_newer_results() {
        let s = Session::default();
        let rev = Revision::default();
        let version = || (rev.read(), 1, false);
        std::thread::scope(|scope| {
            s.get_or_query("a", &Ticket::new(), version, || {
                scope
                    .spawn(|| {
                        rev.advance();
                        s.get_or_query("a", &Ticket::new(), version, || {
                            vec![Hit::answer("x", "id", "", "new", "")]
                        });
                    })
                    .join()
                    .unwrap();
                Vec::new()
            });
        });
        assert_eq!(
            s.get_or_query("a", &Ticket::new(), version, || panic!())[0].title,
            "new"
        );
        assert!(s
            .get_or_query("a", &Ticket::new(), || (1, 2, false), Vec::new)
            .is_empty());
        assert_eq!(
            s.get_or_query(
                "a",
                &Ticket::new(),
                || (1, 2, true),
                || vec![Hit::answer("x", "id", "", "english", "")]
            )
            .len(),
            1
        );
    }
}
