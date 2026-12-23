#[path = "atomic.rs"]
mod atomic;
#[path = "file_edit.rs"]
mod file_edit;
#[path = "json_file.rs"]
mod json_file;
pub(crate) use atomic::{append_private, persist_unique, private_directory, read_optional};
pub use atomic::{atomic_write, sha256_file};
pub(crate) use file_edit::{commit, FileEdit};
pub(crate) use json_file::{check_version, read_json, write_json, JsonVersion};
use rusqlite::Connection;
use std::sync::{Mutex, MutexGuard};

const SQLITE_SUFFIXES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

// SQLite 会原地写入主库和辅助文件，连接前检查所有已存在的文件。
fn database_files_are_private(path: &str, uid: libc::uid_t) -> bool {
    SQLITE_SUFFIXES.iter().all(|suffix| {
        match std::fs::symlink_metadata(format!("{path}{suffix}")) {
            Ok(meta) => atomic::is_private_file(&meta, uid),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    })
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum StorageError {
    #[error("数据库操作失败 {reason}")]
    Failure { reason: String },
    #[error("数据库或日志路径不可用")]
    InvalidPath,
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
/// JSON 中的凭据引用。旧配置使用原始字符串。
#[uniffi::export]
pub fn credential_prefix() -> String {
    "keychain:".into()
}

pub struct Store(Mutex<Connection>);
impl Store {
    pub fn open(path: String, schema: &str) -> DbResult<Self> {
        if path != ":memory:" && !database_files_are_private(&path, atomic::effective_uid()) {
            return Err(StorageError::InvalidPath);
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
    use std::fs;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    fn staged_file(dir: &Path) -> PathBuf {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "tmp"))
            .unwrap()
    }

    #[test]
    fn first_write_never_replaces_a_file_created_after_the_check() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("original");
        let result = atomic::publish::<String>(&path, "backup", true, || {
            fs::write(&path, "other").unwrap();
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn atomic_write_preserves_check_errors_and_cleans_up() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("nested");
        let path = dir.join("config");
        atomic_write(&path, "original").unwrap();
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        let error =
            atomic::publish(&path, "new", false, || Err("conflict".to_owned())).unwrap_err();
        assert_eq!(error, "conflict");
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        atomic_write(&path, "retry").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"retry");
    }

    #[test]
    fn atomic_write_rejects_unsafe_paths_before_and_during_commit() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let path = dir.join("config");
        let other = dir.join("other");
        fs::write(&other, "original").unwrap();
        symlink(dir, &path).unwrap();
        assert!(atomic_write(&path.join("other"), "new").is_err());
        fs::remove_file(&path).unwrap();
        for link in [symlink::<&PathBuf, &PathBuf>, fs::hard_link] {
            let replace = || -> Result<(), String> {
                link(&other, &path).unwrap();
                Ok(())
            };
            assert!(atomic::publish(&path, "new", false, replace).is_err());
            assert!(atomic_write(&path, "new").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"original");
            fs::remove_file(&path).unwrap();
        }
        symlink(dir.join("missing"), &path).unwrap();
        assert!(atomic_write(&path, "new").is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read(&other).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    }

    #[test]
    fn atomic_write_does_not_publish_or_delete_a_substituted_temp_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let path = dir.join("config");
        fs::write(&path, "original").unwrap();
        let result = atomic::publish::<String>(&path, "new", false, || {
            let tmp = staged_file(dir);
            fs::rename(&tmp, dir.join("moved")).unwrap();
            fs::write(tmp, "unrelated").unwrap();
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read(staged_file(dir)).unwrap(), b"unrelated");
    }

    #[test]
    fn atomic_write_cleans_only_the_original_directory_after_a_swap() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("current");
        let moved = root.path().join("moved");
        let path = dir.join("config");
        atomic_write(&path, "original").unwrap();
        let result = atomic::publish::<String>(&path, "new", false, || {
            let tmp = staged_file(&dir);
            fs::rename(&dir, &moved).unwrap();
            fs::create_dir(&dir).unwrap();
            fs::write(tmp, "unrelated").unwrap();
            Ok(())
        });
        assert!(result.is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(staged_file(&dir)).unwrap(), b"unrelated");
        assert_eq!(fs::read(moved.join("config")).unwrap(), b"original");
        assert_eq!(fs::read_dir(moved).unwrap().count(), 1);
    }

    #[test]
    fn private_append_skips_links_exposed_and_locked_files_before_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let other = dir.path().join("other");
        append_private(&path, b"original", 1).unwrap();
        let append = |path: &std::path::Path| assert!(append_private(path, b"new", 1).is_err());

        symlink(&path, &other).unwrap();
        append(&other);
        fs::remove_file(&other).unwrap();
        symlink(dir.path(), &other).unwrap();
        append(&other.join("log"));
        fs::remove_file(&other).unwrap();
        fs::hard_link(&path, &other).unwrap();
        append(&path);
        fs::remove_file(&other).unwrap();

        let file = fs::File::open(&path).unwrap();
        file.lock().unwrap();
        append(&path);
        file.unlock().unwrap();
        file.set_permissions(fs::Permissions::from_mode(0o644))
            .unwrap();
        append(&path);
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o644);
    }

    #[test]
    fn database_rejects_files_owned_by_another_user() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("data.db").to_string_lossy().into_owned();
        let uid = atomic::effective_uid();
        for suffix in SQLITE_SUFFIXES {
            let file = format!("{db}{suffix}");
            fs::write(&file, b"untouched").unwrap();
            assert!(database_files_are_private(&db, uid));
            assert!(!database_files_are_private(&db, uid.wrapping_add(1)));
            assert_eq!(fs::read(&file).unwrap(), b"untouched");
            fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn db_and_journal_never_share_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        let db = dir.path().join("data.db").to_string_lossy().into_owned();
        fs::write(&other, "untouched").unwrap();
        for suffix in SQLITE_SUFFIXES {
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
