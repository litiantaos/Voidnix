#[path = "atomic.rs"]
mod atomic;
pub use atomic::{atomic_write, read_private, sha256_file};
use rusqlite::Connection;
use std::os::unix::fs::MetadataExt;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum StorageError {
    #[error("数据库操作失败 {reason}")]
    Failure { reason: String },
    #[error("记录已失效")]
    Stale,
}
impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Failure {
            reason: e.to_string(),
        }
    }
}
pub type DbResult<T> = Result<T, StorageError>;
pub struct Store(Mutex<Connection>);
impl Store {
    pub fn open(path: String, schema: &str) -> DbResult<Self> {
        if path != ":memory:" {
            // SQLite 会原地写主库与日志，不能让其他数据副本通过链接共享它们。
            for suffix in ["", "-wal", "-shm", "-journal"] {
                match std::fs::symlink_metadata(format!("{path}{suffix}")) {
                    Ok(info) if info.is_file() && info.nlink() == 1 => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => {
                        return Err(StorageError::Failure {
                            reason: "数据库或日志路径不可用".into(),
                        })
                    }
                }
            }
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA wal_autocheckpoint=200;
             PRAGMA cache_size=-1024;",
        )?;
        db.execute_batch(schema)?;
        Ok(Self(Mutex::new(db)))
    }
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn db_and_journal_never_share_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        let db = dir.path().join("data.db").to_string_lossy().into_owned();
        fs::write(&other, "untouched").unwrap();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let file = format!("{db}{suffix}");
            for link in [true, false] {
                if link {
                    symlink(&other, &file).unwrap();
                } else {
                    fs::hard_link(&other, &file).unwrap();
                }
                assert!(Store::open(db.clone(), "CREATE TABLE data(v)").is_err());
                assert_eq!(fs::read_to_string(&other).unwrap(), "untouched");
                fs::remove_file(&file).unwrap();
            }
        }
        assert!(Store::open(db, "CREATE TABLE data(v)").is_ok());
    }
}
