//! 按读到的原文提交一组关联文件。缺失与空文件分别处理。
use super::atomic::{publish, read_optional};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn read(path: &Path) -> Result<Option<String>, String> {
    read_optional(path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))
}

pub(crate) struct FileEdit {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl FileEdit {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let before = read(&path)?;
        Ok(Self {
            path,
            after: before.clone(),
            before,
        })
    }

    pub(crate) fn verify(&self) -> Result<(), String> {
        self.check(&self.before)
    }

    pub(crate) fn rollback(&self) -> Result<(), String> {
        if self.before == self.after {
            return Ok(());
        }
        self.replace(&self.after, &self.before, || Ok(()))
    }

    fn check(&self, expected: &Option<String>) -> Result<(), String> {
        if &read(&self.path)? != expected {
            return Err(format!("{} 已被其他程序修改，请重试", self.path.display()));
        }
        Ok(())
    }

    fn replace(
        &self,
        expected: &Option<String>,
        value: &Option<String>,
        check_others: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let check = || {
            check_others()?;
            self.check(expected)
        };
        if let Some(text) = value {
            publish(&self.path, text, expected.is_none(), check)
        } else {
            check()?;
            fs::remove_file(&self.path)
                .map_err(|e| format!("删除 {} 失败: {e}", self.path.display()))
        }
    }
}

/// 全部预检后再逐项替换。后续失败时，只回退内容仍与本次写入一致的文件。
pub(crate) fn commit(changes: &[FileEdit]) -> Result<(), String> {
    for change in changes {
        change.verify()?;
    }
    for (index, change) in changes.iter().enumerate() {
        if change.before == change.after {
            continue;
        }
        let prior = &changes[..index];
        let result = change.replace(&change.before, &change.after, || {
            for file in prior {
                file.check(&file.after)?;
            }
            for file in &changes[index + 1..] {
                file.check(&file.before)?;
            }
            Ok(())
        });
        if let Err(mut error) = result {
            for file in prior.iter().rev() {
                if let Err(reason) = file.rollback() {
                    error.push_str(&format!("，回退失败: {reason}"));
                }
            }
            return Err(error);
        }
    }
    Ok(())
}
