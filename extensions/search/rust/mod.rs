//! 文件系统建立只读快照。慢扫描不持有读锁，旧查询可以继续使用原快照。
use crate::{
    launcher::{score_fields, Revision},
    runtime::storage::{DbResult, StorageError, Store},
    Category, Hit, Ticket,
};
use notify::{RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc, Mutex, RwLock,
    },
    time::Duration,
};
mod files;
use files::Files;
mod app_discovery;
mod mdfind;
mod pinyin;
mod rank;
mod scan;
mod spotlight {
    use super::{scan::scan_dir_names, HashMap};
    include!("spotlight.rs");
    pub fn files(allow: bool) -> Option<HashMap<String, (u32, Option<String>)>> {
        query_file_usage(allow)
    }
    pub fn timestamp(s: &str) -> Option<i64> {
        parse_spotlight_hours(s).map(|h| h * 3600)
    }
}
const FILE_IGNORE_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    ".next",
    ".nuxt",
    "dist",
    "build",
    "out",
    "target",
    ".cache",
    "__pycache__",
    ".venv",
    "venv",
    ".npm",
    ".yarn",
    ".pnpm-store",
    ".terraform",
    "DerivedData",
    ".swiftpm",
    ".bundle",
];

const FILE_MAX_DEPTH: u32 = 6;
const FILE_MAX_ENTRIES: usize = 50_000;

fn now() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs() as i64
}
#[derive(Default)]
struct Usage {
    local: HashMap<String, (u32, i64)>,
    system: HashMap<String, (u32, i64)>,
}
impl Usage {
    fn effective(&self, path: &str) -> (u32, i64) {
        let (count, last) = self.local.get(path).copied().unwrap_or_default();
        let (sc, sl) = self.system.get(path).copied().unwrap_or_default();
        (count.max(sc), last.max(sl))
    }
    fn boost(&self, path: &str, at: i64) -> i32 {
        let (count, last) = self.effective(path);
        rank::frequency_score(count) + rank::age_score((at - last) / 3600)
    }
}

#[derive(Default)]
struct Directories {
    observer: Option<notify::RecommendedWatcher>,
    roots: Vec<PathBuf>,
}

#[derive(uniffi::Object)]
pub struct FileIndex {
    usage: RwLock<Usage>,
    store: Store,
    apps: RwLock<Vec<(String, String)>>,
    docs: RwLock<Arc<Files>>,
    directories: Mutex<Directories>,
    spotlight_pending: AtomicBool,
    pub(crate) revision: Revision,
}
#[uniffi::export]
impl FileIndex {
    #[uniffi::constructor]
    pub fn new(path: String) -> DbResult<Self> {
        let store = Store::open(
            path,
            "CREATE TABLE IF NOT EXISTS usage(path TEXT PRIMARY KEY,count INTEGER,last INTEGER)",
        )?;
        let local = store
            .lock()
            .prepare("SELECT path,count,last FROM usage")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<Result<HashMap<_, _>, _>>()?;
        Ok(Self {
            usage: RwLock::new(Usage {
                local,
                ..Default::default()
            }),
            store,
            apps: RwLock::default(),
            docs: RwLock::default(),
            directories: Mutex::default(),
            spotlight_pending: AtomicBool::new(false),
            revision: Revision::default(),
        })
    }
    pub fn opened(&self, path: String) -> DbResult<()> {
        let time = now();
        let db = self.store.lock();
        db.execute("INSERT INTO usage VALUES(?1,1,?2) ON CONFLICT(path) DO UPDATE SET count=count+1,last=excluded.last",rusqlite::params![path,time])?;
        let mut u = self.usage.write().unwrap();
        let e = u.local.entry(path).or_default();
        e.0 += 1;
        e.1 = time;
        self.revision.advance();
        if u.local.len() > 5000 {
            db.execute(
                "DELETE FROM usage WHERE path IN (SELECT path FROM usage ORDER BY last LIMIT 500)",
                [],
            )?;
            u.local = db
                .prepare("SELECT path,count,last FROM usage")?
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<Result<HashMap<_, _>, _>>()?;
        }
        Ok(())
    }
    pub fn discover_apps(&self) -> u64 {
        let (mut apps, count) = app_discovery::collect_apps_with_metadata();
        self.spotlight_pending.store(count == 0, Ordering::Relaxed);
        let mut seen = HashSet::new();
        apps.retain(|(path, _)| seen.insert(path.clone()));
        let count = apps.len();
        *self.apps.write().unwrap() = apps;
        self.revision.advance();
        count as u64
    }
    /// 按路径在当前应用快照里查名，不复制整个索引。
    pub fn application_names(&self, paths: Vec<String>) -> HashMap<String, String> {
        let selected: HashSet<_> = paths.into_iter().collect();
        self.apps
            .read()
            .unwrap()
            .iter()
            .filter(|(path, _)| selected.contains(path))
            .cloned()
            .collect()
    }

    pub fn refresh_usage(&self, full_disk: bool) {
        if self.spotlight_pending.load(Ordering::Relaxed) && app_discovery::mdfind_app_count() > 0 {
            self.discover_apps();
        }
        let mut usage = HashMap::new();
        for group in [
            app_discovery::query_app_usage(),
            spotlight::files(full_disk),
        ] {
            let Some(group) = group else { return };
            for (path, (count, s)) in group {
                usage.insert(
                    path,
                    (
                        count,
                        s.as_deref().and_then(spotlight::timestamp).unwrap_or(0),
                    ),
                );
            }
        }
        self.usage.write().unwrap().system = usage;
        self.revision.advance();
    }
    pub fn scan(&self, roots: Vec<String>) -> u64 {
        self.index_files(roots)
    }
    /// 在「搜索」入口内，现版直接展示应用和文件候选，跳过全局分组截断。
    pub fn lookup(&self, input: String, ticket: Arc<Ticket>) -> Vec<Hit> {
        if ticket.cancelled() {
            return vec![];
        }
        let mut hits: Vec<_> = self
            .apps
            .read()
            .unwrap()
            .iter()
            .map(|(path, name)| path_hit(Category::Application, name, path))
            .collect();
        let q = input.trim().to_lowercase();
        if q.encode_utf16().count() >= 2 {
            hits.extend(self.candidates(&q, &ticket, false));
        }
        hits
    }

    pub fn file_count(&self) -> u64 {
        self.docs.read().unwrap().len() as u64
    }
    pub fn watch(self: Arc<Self>, full_disk: bool) -> DbResult<u64> {
        let home = dirs::home_dir().unwrap_or_default();
        let roots: Vec<_> = scan::scan_dir_names(full_disk)
            .map(|name| home.join(name))
            .filter(|p| p.is_dir())
            .collect();
        let mut app_dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
            home.join("Applications"),
        ];
        app_dirs.retain(|p| p.is_dir());
        let (tx, rx) = mpsc::sync_channel(1);
        // 一次突发只发一个唤醒信号。代码目录频繁变化时绝不跟着重扫应用。
        const FILES: u8 = 1;
        const APPS: u8 = 2;
        let dirty = Arc::new(AtomicU8::new(0));
        let pending = dirty.clone();
        let apps = app_dirs.clone();
        let observer = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            let mut mask = 0;
            for path in event.paths {
                if path.iter().any(|part| {
                    part.to_str()
                        .is_some_and(|s| s.starts_with('.') || FILE_IGNORE_DIRS.contains(&s))
                }) {
                    continue;
                }
                mask |= if apps.iter().any(|p| path.starts_with(p)) {
                    APPS
                } else {
                    FILES
                };
            }
            if mask != 0 && pending.fetch_or(mask, Ordering::Relaxed) == 0 {
                let _ = tx.try_send(());
            }
        })
        .and_then(|mut watcher| {
            for path in &roots {
                watcher.watch(path, RecursiveMode::Recursive)?;
            }
            for path in &app_dirs {
                watcher.watch(path, RecursiveMode::NonRecursive)?;
            }
            Ok(watcher)
        });
        // 监听初始化失败也要按当前权限重建，不能继续使用之前的目录和快照。
        let count = self.replace_directories(roots, observer)?;
        let weak = Arc::downgrade(&self);
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                std::thread::sleep(Duration::from_millis(1100));
                let mask = dirty.swap(0, Ordering::Relaxed);
                let Some(index) = weak.upgrade() else { break };
                if mask & FILES != 0 {
                    index.rescan();
                }
                if mask & APPS != 0 {
                    index.discover_apps();
                }
            }
        });
        Ok(count)
    }
}

impl FileIndex {
    pub fn apps(&self, q: &str) -> Vec<Hit> {
        let list = self.apps.read().unwrap();
        let usage = self.usage.read().unwrap();
        let at = now();
        let mut apps = vec![];
        for (path, name) in list.iter() {
            let rank = if q.is_empty() {
                0
            } else {
                score_fields(name, path, q)
            };
            if rank > 0 || q.is_empty() {
                apps.push((-(rank + usage.boost(path, at)), name, path))
            }
        }
        apps.sort_by_key(|e| e.0);
        apps.into_iter()
            .take(12)
            .map(|(_, name, path)| path_hit(Category::Application, name, path))
            .collect()
    }
}
fn path_hit(kind: Category, name: &str, path: &str) -> Hit {
    Hit {
        owner: "search".into(),
        identity: path.into(),
        title: name.into(),
        detail: path.into(),
        kind,
        value: String::new(),
        icon: String::new(),
    }
}
impl FileIndex {
    fn index_files(&self, roots: impl IntoIterator<Item = impl AsRef<Path>>) -> u64 {
        let mut docs = Files::default();
        for root in roots {
            docs.scan(root.as_ref(), 0)
        }
        let count = docs.len();
        *self.docs.write().unwrap() = Arc::new(docs);
        self.revision.advance();
        count as u64
    }

    fn replace_directories(
        &self,
        roots: Vec<PathBuf>,
        observer: notify::Result<notify::RecommendedWatcher>,
    ) -> DbResult<u64> {
        let mut dirs = self.directories.lock().unwrap();
        dirs.roots = roots;
        dirs.observer = None;
        let count = self.index_files(&dirs.roots);
        dirs.observer = Some(observer.map_err(|e| StorageError::Failure {
            reason: e.to_string(),
        })?);
        Ok(count)
    }

    // 旧事件可能还在防抖窗口内。扫描只读当前范围，与范围切换串行，不阻塞搜索读取快照。
    fn rescan(&self) {
        let dirs = self.directories.lock().unwrap();
        self.index_files(&dirs.roots);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_file_events_follow_current_access_even_if_observation_fails() {
        let index = FileIndex::new(":memory:".into()).unwrap();
        let allowed = tempfile::tempdir().unwrap();
        let removed = tempfile::tempdir().unwrap();
        let normal = allowed.path().to_owned();
        let private = removed.path().to_owned();
        std::fs::write(normal.join("base"), []).unwrap();
        std::fs::write(private.join("secret"), []).unwrap();
        let observer = notify::recommended_watcher(|_| {}).unwrap();
        index
            .replace_directories(vec![normal.clone(), private], Ok(observer))
            .unwrap();
        assert_eq!(index.file_count(), 2);

        let failure = notify::Error::generic("observer unavailable");
        assert!(index
            .replace_directories(vec![normal.clone()], Err(failure))
            .is_err());
        assert_eq!(index.file_count(), 1);
        std::fs::write(normal.join("next"), []).unwrap();
        index.rescan();
        let ticket = Ticket::default();
        assert!(index.files("secret", &ticket).is_empty());
        assert_eq!(index.files("next", &ticket).len(), 1);
    }

    #[test]
    fn ranking_and_cancel() {
        let index = FileIndex::new(":memory:".into()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for i in 0..100 {
            std::fs::write(dir.path().join(format!("测试{i}")), []).unwrap();
        }
        let prefix = dir.path().to_str().unwrap();
        index.scan(vec![prefix.into()]);
        let ticket = Ticket::default();
        assert_eq!(index.files("cs", &ticket).len(), 20);
        index.opened(format!("{prefix}/测试97")).unwrap();
        assert_eq!(
            index.files("测试", &ticket)[0].identity,
            format!("{prefix}/测试97")
        );
        ticket.cancel();
        assert!(index.files("cs", &ticket).is_empty());
    }
}
