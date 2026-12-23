//! 历史的唯一写者。全局匹配只访问最近的轻量快照，不读图片或完整正文。
use crate::{
    launcher::{score, score_with_minimum, Revision, Ticket},
    runtime::storage::{sha256_file, DbResult, StorageError, Store},
    Category, Hit,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};
include!("privacy.rs");

const DEFAULT_DAYS: i32 = 30;
const PERIODS: [i32; 4] = [15, DEFAULT_DAYS, 90, 0];
const ROW_LIMIT: u32 = 5_000;
const HOME_LIMIT: u32 = 500;
const PREVIEW_CHARS: u32 = 200;
const PREFILL_WINDOW: Duration = Duration::from_secs(3);

#[derive(uniffi::Record)]
pub struct ClipRetention {
    pub days: i32,
    pub periods: Vec<i32>,
    pub limit: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Clip {
    pub id: i64,
    pub kind: String,
    pub content: String,
    pub source: String,
    pub time: i64,
    pub favorite: bool,
    pub size: i64,
    pub width: i32,
    pub height: i32,
}
fn title<'a>(kind: &str, content: &'a str, english: bool) -> std::borrow::Cow<'a, str> {
    match kind {
        "image" => if english { "[Image]" } else { "[图片]" }.into(),
        "file" => format!(
            "{} {}",
            if english { "[File]" } else { "[文件]" },
            content.rsplit('/').next().unwrap_or("")
        )
        .into(),
        _ if content.contains('\n') => content.replace("\r\n", " ").replace('\n', " ").into(),
        _ => content.into(),
    }
}

#[derive(Clone, Copy)]
struct CopyEvent {
    id: i64,
    at: Instant,
}

struct Snapshot {
    rows: Vec<Clip>,
    copied: Option<CopyEvent>,
}

impl Snapshot {
    fn prefill(&self, now: Instant) -> Option<String> {
        let event = self.copied?;
        if now.checked_duration_since(event.at)? > PREFILL_WINDOW {
            return None;
        }
        self.rows
            .iter()
            .find(|row| row.id == event.id)
            .map(|row| row.content.clone())
    }
}

#[derive(uniffi::Object)]
pub struct ClipboardStore {
    db: Store,
    dir: PathBuf,
    cache: RwLock<Snapshot>,
    pub(crate) revision: Revision,
}
fn read_clip(r: &rusqlite::Row<'_>) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: r.get(0)?,
        kind: r.get(1)?,
        content: r.get(2)?,
        source: r.get(3)?,
        time: r.get(4)?,
        favorite: r.get(5)?,
        size: r.get(6)?,
        width: r.get(7)?,
        height: r.get(8)?,
    })
}
const COLUMNS: &str =
    "id,kind,CASE WHEN kind='text' AND ?2 IS NOT NULL THEN substr(content,1,?2) ELSE content END,
                       source,time,favorite,size,width,height";
fn clock() -> i64 {
    #[cfg(feature = "fixtures")]
    if *crate::fixtures::VISUAL {
        // 仍是当天记录，保留界面真实的短时间格式和按序号排序路径。
        return chrono::Local::now()
            .with_time(chrono::NaiveTime::from_hms_opt(12, 34, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
    }
    chrono::Utc::now().timestamp_millis()
}
impl ClipboardStore {
    fn configured_days(db: &Connection) -> DbResult<i32> {
        Ok(db.query_row("SELECT days FROM settings", [], |r| r.get(0))?)
    }
    fn validate_days(days: i32) -> DbResult<()> {
        if PERIODS.contains(&days) {
            Ok(())
        } else {
            Err(StorageError::Stale)
        }
    }
    // 数据库随目录整包移动。图片只保存扩展自己生成的文件名，返回界面时才补全路径。
    fn image_name<'a>(&self, path: &'a Path) -> Option<&'a str> {
        let parent = path.parent()?;
        if !parent.as_os_str().is_empty() && parent != self.dir {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        if stem.len() != 36
            || uuid::Uuid::try_parse(stem).is_err()
            || !matches!(
                path.extension()?.to_str()?,
                "png" | "jpg" | "gif" | "webp" | "bmp"
            )
        {
            return None;
        }
        path.file_name()?.to_str()
    }
    fn image_file(&self, content: &str) -> Option<PathBuf> {
        let path = self.dir.join(self.image_name(Path::new(content))?);
        let info = path.symlink_metadata().ok()?;
        (info.is_file() && info.nlink() == 1).then_some(path)
    }
    // 历史只保存相对文件名。仅当字节数相同才在采集队列流式比对，不改库表或重写旧图片。
    fn duplicate_image(&self, db: &Connection, clip: &Clip) -> DbResult<Option<String>> {
        let file = self.image_file(&clip.content).ok_or(StorageError::Stale)?;
        let mut stmt = db.prepare_cached(
            "SELECT content FROM clips WHERE kind='image' AND size=?1 ORDER BY favorite DESC,time DESC",
        )?;
        let mut digest = None;
        for row in stmt.query_map([clip.size], |r| r.get::<_, String>(0))? {
            let content = row?;
            let Some(other) = self.image_file(&content) else {
                continue;
            };
            if file == other || file.extension() != other.extension() {
                continue;
            }
            let hash = digest.get_or_insert_with(|| sha256_file(&file));
            if let Ok(hash) = hash {
                if sha256_file(&other).is_ok_and(|old| old == *hash) {
                    return Ok(Some(content));
                }
            }
        }
        Ok(None)
    }
    fn resolve(&self, mut row: Clip) -> DbResult<Clip> {
        if row.kind == "image" {
            row.content = self
                .image_file(&row.content)
                .ok_or(StorageError::Stale)?
                .to_string_lossy()
                .into_owned();
        }
        Ok(row)
    }
    fn load(db: &Connection) -> DbResult<Vec<Clip>> {
        let mut stmt = db.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM clips ORDER BY time DESC,id DESC LIMIT ?1"
        ))?;
        let records = stmt
            .query_map(params![HOME_LIMIT, PREVIEW_CHARS], read_clip)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(records)
    }
    fn update(
        &self,
        edit: impl FnOnce(&Connection, &mut Option<CopyEvent>) -> DbResult<()>,
    ) -> DbResult<()> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        // 数据库锁串行化写入。只有事务提交成功才一起发布预览与本次采集事件。
        let mut copied = self.cache.read().unwrap().copied;
        edit(&tx, &mut copied)?;
        let rows = Self::load(&tx)?;
        tx.commit()?;
        *self.cache.write().unwrap() = Snapshot { rows, copied };
        self.revision.advance();
        Ok(())
    }
    // 删除事务只带回本次删除的图片路径。先提交，再校验目录与剩余引用。
    fn remove(&self, ids: Option<&[i64]>) -> DbResult<()> {
        let mut removed = Vec::new();
        self.update(|db, _| {
            let predicate = if ids.is_some() { "id=?1" } else { "favorite=0" };
            let mut stmt = db.prepare_cached(&format!(
                "DELETE FROM clips WHERE {predicate} RETURNING CASE WHEN kind='image' THEN content END"
            ))?;
            let mut collect = |params: &[i64]| -> DbResult<()> {
                let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
                while let Some(row) = rows.next()? {
                    if let Some(path) = row.get::<_, Option<String>>(0)? {
                        removed.push(self.dir.join(path));
                    }
                }
                Ok(())
            };
            match ids {
                None => collect(&[])?,
                Some(ids) => {
                    for &id in ids { collect(&[id])?; }
                }
            }
            Ok(())
        })?;
        if removed.is_empty() {
            return Ok(());
        }
        self.unlink(removed)
    }
    fn prune(&self) -> DbResult<()> {
        let Ok(files) = std::fs::read_dir(&self.dir) else {
            return Ok(());
        };
        // 兜底收集崩溃或过期清理留下的孤儿。跳过刚写入、可能尚未入库的图片。
        self.unlink(files.flatten().map(|e| e.path()).filter(|path| {
            path.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 60)
        }))
    }
    fn unlink(&self, paths: impl IntoIterator<Item = PathBuf>) -> DbResult<()> {
        if self.dir.as_os_str().is_empty() {
            return Ok(());
        }
        let db = self.db.lock();
        let mut stmt =
            db.prepare_cached("SELECT 1 FROM clips WHERE kind='image' AND content IN (?1,?2)")?;
        for path in paths {
            let Some(name) = self.image_name(&path) else {
                continue;
            };
            if path.parent() == Some(self.dir.as_path())
                && !stmt.exists(params![name, path.to_string_lossy()])?
            {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }
    fn read_ids(&self, ids: Vec<i64>, preview: Option<u32>) -> DbResult<Vec<Clip>> {
        let db = self.db.lock();
        let mut stmt = db.prepare_cached(&format!("SELECT {COLUMNS} FROM clips WHERE id=?1"))?;
        ids.into_iter()
            .map(|id| {
                stmt.query_row(params![id, preview], read_clip)
                    .optional()?
                    .ok_or(StorageError::Stale)
                    .and_then(|row| self.resolve(row))
            })
            .collect()
    }
    pub fn matches(&self, q: &str, english: bool) -> Vec<Hit> {
        let q = q.trim().to_lowercase();
        let cache = self.cache.read().unwrap();
        let mut matches: Vec<_> = cache
            .rows
            .iter()
            .filter_map(|c| {
                let rank = if q.is_empty() {
                    1
                } else {
                    score(&title(&c.kind, &c.content, english), &q)
                };
                (rank > 0).then_some((-rank, c))
            })
            .collect();
        matches.sort_by_key(|x| x.0);
        matches
            .into_iter()
            .take(crate::launcher::global_tool_limit() as usize)
            .filter_map(|(_, c)| self.resolve(c.clone()).ok())
            .map(|c| Hit {
                owner: "clipboard".into(),
                identity: c.id.to_string(),
                title: title(&c.kind, &c.content, english).into_owned(),
                detail: c.source,
                kind: Category::Clipboard,
                value: c.time.to_string(),
                icon: match c.kind.as_str() {
                    "image" => "image-line",
                    "file" => "file-line",
                    _ => "file-text-line",
                }
                .into(),
            })
            .collect()
    }
}
#[uniffi::export]
impl ClipboardStore {
    #[uniffi::constructor]
    pub fn new(path: String) -> DbResult<Self> {
        let dir = if path == ":memory:" {
            PathBuf::new()
        } else {
            PathBuf::from(&path).with_file_name("images")
        };
        let db = Store::open(
            path,
            &format!("CREATE TABLE IF NOT EXISTS clips(
            id INTEGER PRIMARY KEY AUTOINCREMENT,kind TEXT NOT NULL,content TEXT NOT NULL,source TEXT,
            time INTEGER NOT NULL,favorite INTEGER NOT NULL DEFAULT 0,size INTEGER,width INTEGER,height INTEGER);
            CREATE INDEX IF NOT EXISTS by_time ON clips(time DESC,id DESC);
            CREATE TABLE IF NOT EXISTS settings(days INTEGER);
            INSERT INTO settings SELECT {DEFAULT_DAYS} WHERE NOT EXISTS(SELECT * FROM settings);"),
        )?;
        // 启动只读取记录。过期清理在采集或调整保留期时执行。
        let rows = Self::load(&db.lock())?;
        let store = Self {
            db,
            dir,
            cache: RwLock::new(Snapshot { rows, copied: None }),
            revision: Revision::default(),
        };
        Self::validate_days(Self::configured_days(&store.db.lock())?)?;
        Ok(store)
    }
    pub fn retention(&self) -> DbResult<ClipRetention> {
        Ok(ClipRetention {
            days: Self::configured_days(&self.db.lock())?,
            periods: PERIODS.to_vec(),
            limit: ROW_LIMIT,
        })
    }
    /// 用户更改保留时间时，若删除数量超过已确认值，返回需要确认的条数，不改变设置和记录。
    /// 定时清理传入 None，在同一事务内读当前策略，避免覆盖刚刚修改的设置。
    pub fn retain_days(&self, days: Option<i32>, confirmed: i64) -> DbResult<i64> {
        let mut pending = 0;
        self.update(|db, _| {
            let period = match days {
                Some(value) => value,
                None => Self::configured_days(db)?,
            };
            Self::validate_days(period)?;
            let cutoff = if period == 0 {
                db.query_row(
                    "SELECT time FROM clips ORDER BY time DESC LIMIT 1 OFFSET ?1",
                    [ROW_LIMIT - 1],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                Some(clock() - chrono::Duration::days(i64::from(period)).num_milliseconds())
            };
            if days.is_some() {
                let count = db.query_row(
                    "SELECT count(*) FROM clips WHERE favorite=0 AND time<?1",
                    [cutoff],
                    |r| r.get::<_, i64>(0),
                )?;
                if count > confirmed {
                    pending = count;
                    return Ok(());
                }
                db.execute("UPDATE settings SET days=?1", [period])?;
            }
            if let Some(cutoff) = cutoff {
                db.execute("DELETE FROM clips WHERE favorite=0 AND time<?1", [cutoff])?;
            }
            Ok(())
        })?;
        if pending == 0 {
            self.prune()?;
        }
        Ok(pending)
    }
    /// 只返回稳定的记录编号。没有关键词时无需读取文本，预览由可见区按需取回。
    pub fn history(
        &self,
        query: String,
        kind: String,
        favorites: bool,
        english: bool,
        ticket: Arc<Ticket>,
    ) -> DbResult<Vec<i64>> {
        let q = query.trim().to_lowercase();
        let mut matches = Vec::new();
        {
            let db = self.db.lock();
            let mut stmt = db.prepare_cached(
                "SELECT id, kind, CASE WHEN ?3 OR kind='image' THEN content ELSE '' END
                 FROM clips WHERE (?1=0 OR favorite=1) AND (?2='all' OR kind=?2)
                 ORDER BY time DESC,id DESC",
            )?;
            let mut rows = stmt.query(params![favorites, kind, !q.is_empty()])?;
            while let Some(row) = rows.next()? {
                if ticket.cancelled() {
                    return Ok(Vec::new());
                }
                let kind = row.get::<_, String>(1)?;
                let content = row.get::<_, String>(2)?;
                if kind == "image" && self.image_file(&content).is_none() {
                    continue;
                }
                let rank = if q.is_empty() {
                    1
                } else {
                    score_with_minimum(&title(&kind, &content, english), &q, 1)
                };
                if rank > 0 {
                    matches.push((-rank, row.get::<_, i64>(0)?));
                }
            }
        }
        if !q.is_empty() {
            matches.sort_by_key(|x| x.0);
        }
        Ok(matches.into_iter().map(|(_, id)| id).collect())
    }
    pub fn previews(&self, ids: Vec<i64>) -> DbResult<Vec<Clip>> {
        self.read_ids(ids, Some(PREVIEW_CHARS))
    }
    pub fn accepts_source(&self, source: String) -> bool {
        !is_password_manager(&source)
    }
    pub fn insert(&self, mut clip: Clip) -> DbResult<bool> {
        let at = Instant::now();
        if clip.kind == "text" {
            let text = clip.content.trim();
            if text.is_empty() || is_all_emoji(text) || should_drop_text(text, &clip.source) {
                return Ok(false);
            }
            if text.len() != clip.content.len() {
                clip.content = text.to_owned();
            }
        } else if clip.content.is_empty()
            || is_password_manager(&clip.source)
            || !matches!(clip.kind.as_str(), "image" | "file")
        {
            return Ok(false);
        }
        if clip.kind == "image" {
            let Some(name) = self.image_name(Path::new(&clip.content)) else {
                return Ok(false);
            };
            clip.content = name.to_owned();
        }
        let mut redundant = None;
        self.update(|db, copied| {
            if clip.kind == "image" {
                if let Some(previous) = self.duplicate_image(db, &clip)? {
                    redundant = Some(self.dir.join(&clip.content));
                    clip.content = previous;
                }
            }
            let time = clock();
            let existing = db
                .query_row(
                    "UPDATE clips SET source=?3,time=?4 WHERE kind=?1 AND content=?2 RETURNING id",
                    params![clip.kind, clip.content, clip.source, time],
                    |row| row.get(0),
                )
                .optional()?;
            let id = if let Some(id) = existing {
                id
            } else {
                db.execute(
                    "INSERT INTO clips(kind,content,source,time,size,width,height)
                     VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        clip.kind,
                        clip.content,
                        clip.source,
                        time,
                        clip.size,
                        clip.width,
                        clip.height
                    ],
                )?;
                db.last_insert_rowid()
            };
            *copied = (clip.kind == "text").then_some(CopyEvent { id, at });
            Ok(())
        })?;
        if let Some(path) = redundant {
            self.unlink([path])?;
        }
        Ok(true)
    }
    pub fn fetch(&self, ids: Vec<i64>) -> DbResult<Vec<Clip>> {
        self.read_ids(ids, None)
    }
    pub fn recently_copied(&self) -> Option<String> {
        self.cache.read().unwrap().prefill(Instant::now())
    }
    pub fn edit(&self, id: i64, text: String) -> DbResult<()> {
        self.update(|db, copied| {
            if copied.is_some_and(|event| event.id == id) {
                *copied = None;
            }
            if db.execute(
                "UPDATE clips SET content=?1 WHERE id=?2 AND kind='text'",
                params![text, id],
            )? == 0
            {
                return Err(StorageError::Stale);
            }
            Ok(())
        })
    }
    pub fn favorite(&self, id: i64) -> DbResult<()> {
        self.update(|db, _| {
            if db.execute("UPDATE clips SET favorite=1-favorite WHERE id=?1", [id])? == 0 {
                return Err(StorageError::Stale);
            }
            Ok(())
        })
    }
    pub fn touched(&self, ids: Vec<i64>) -> DbResult<()> {
        self.update(|db, copied| {
            *copied = None;
            let t = clock();
            for (i, id) in ids.iter().enumerate() {
                db.execute("UPDATE clips SET time=?1 WHERE id=?2", [t - i as i64, *id])?;
            }
            Ok(())
        })
    }
    pub fn delete(&self, ids: Vec<i64>) -> DbResult<()> {
        self.remove(Some(&ids))
    }
    pub fn clear(&self) -> DbResult<()> {
        self.remove(None)
    }
}
#[cfg(any(test, feature = "fixtures"))]
#[uniffi::export]
impl ClipboardStore {
    pub fn list(
        &self,
        query: String,
        kind: String,
        favorites: bool,
        english: bool,
    ) -> DbResult<Vec<Clip>> {
        self.previews(self.history(query, kind, favorites, english, Arc::default())?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_imported_history_does_not_expire_records() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp
            .path()
            .join("clipboard.db")
            .to_string_lossy()
            .into_owned();
        let db = ClipboardStore::new(path.clone()).unwrap();
        assert_eq!(db.retain_days(Some(90), 0).unwrap(), 0);
        db.db
            .lock()
            .execute_batch(
                "INSERT INTO clips(kind,content,source,time,favorite,size,width,height) VALUES
                 ('text','expired','',1,0,0,0,0), ('text','favorite','',2,1,0,0,0);",
            )
            .unwrap();
        drop(db);
        let reopened = ClipboardStore::new(path).unwrap();
        assert_eq!(reopened.retention().unwrap().days, 90);
        assert_eq!(reopened.fetch(vec![1, 2]).unwrap().len(), 2);
        assert_eq!(reopened.matches("expired", true).len(), 1);
        assert_eq!(reopened.retain_days(Some(15), 0).unwrap(), 1);
        assert_eq!(reopened.retention().unwrap().days, 90);
        assert!(reopened.fetch(vec![1]).is_ok());
        reopened.retain_days(None, 0).unwrap();
        assert!(reopened.fetch(vec![1]).is_err());
        assert!(reopened.fetch(vec![2]).unwrap()[0].favorite);
    }

    #[test]
    fn row_limit_applies_only_when_there_is_no_age_limit() {
        let db = ClipboardStore::new(":memory:".into()).unwrap();
        db.db
            .lock()
            .execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<5002)
                 INSERT INTO clips(kind,content,source,time,size,width,height)
                 SELECT 'text',i,'',?1+i,0,0,0 FROM n",
                [clock() - 10000],
            )
            .unwrap();
        assert_eq!(db.retain_days(Some(15), 0).unwrap(), 0);
        assert!(db.fetch(vec![1]).is_ok());
        assert_eq!(db.retain_days(Some(0), 1).unwrap(), 2);
        assert!(db.fetch(vec![1]).is_ok());
        assert_eq!(db.retention().unwrap().days, 15);
        assert_eq!(db.retain_days(Some(0), 2).unwrap(), 0);
        assert_eq!(db.retention().unwrap().days, 0);
        assert!(db.fetch(vec![2]).is_err());
        assert!(db.fetch(vec![3]).is_ok());
    }

    #[test]
    fn home_only_reads_recent_previews_and_favorites_can_be_older() {
        let db = ClipboardStore::new(":memory:".into()).unwrap();
        db.update(|tx, _| {
            tx.execute_batch(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<501)
                 INSERT INTO clips(kind,content,source,time,favorite,size,width,height)
                 SELECT 'text',CASE i WHEN 1 THEN 'oldest' WHEN 2 THEN 'boundary' ELSE 'other' END,
                        '',i,i=1,0,0,0 FROM n",
            )?;
            Ok(())
        })
        .unwrap();
        let visible = db.cache.read().unwrap().rows.clone();
        assert_eq!(visible.len(), 500);
        assert_eq!(visible.last().unwrap().id, 2);
        let history = db.list("".into(), "all".into(), false, false).unwrap();
        assert_eq!(history.len(), 501);
        assert_eq!(history.last().unwrap().id, 1);
        assert_eq!(db.matches("boundary", true)[0].identity, "2");
        assert!(db.matches("oldest", true).is_empty());
        let favorites = db.list("".into(), "text".into(), true, true).unwrap();
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].content, "oldest");
        assert!(db
            .list("".into(), "file".into(), true, true)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn history_matches_full_text_but_only_transfers_previews() {
        let db = ClipboardStore::new(":memory:".into()).unwrap();
        let prefix = "文".repeat(PREVIEW_CHARS as usize);
        let full = format!("{prefix}尾部标记");
        db.insert(text_clip(&full)).unwrap();
        assert!(db.matches("尾部", false).is_empty());
        db.favorite(1).unwrap();
        for q in ["尾部", "weibu"] {
            let hit = db.list(q.into(), "text".into(), true, false).unwrap();
            assert_eq!(hit[0].content, prefix);
            assert_eq!(db.fetch(vec![hit[0].id]).unwrap()[0].content, full);
        }
        let ticket = Arc::new(Ticket::new());
        ticket.cancel();
        assert!(db
            .history("".into(), "all".into(), false, false, ticket)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn relocated_images() {
        let root = tempfile::tempdir().unwrap();
        let stage = root.path().join("stage");
        let images = stage.join("images");
        std::fs::create_dir_all(&images).unwrap();
        let store = |dir: &Path| {
            ClipboardStore::new(dir.join("clipboard.db").to_string_lossy().into_owned()).unwrap()
        };
        let db = store(&stage);
        let mut row = Clip {
            id: 0,
            kind: "image".into(),
            content: String::new(),
            source: "".into(),
            time: 0,
            favorite: false,
            size: 1,
            width: 4,
            height: 4,
        };
        let outside = root.path().join(format!("{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&outside, [1]).unwrap();
        for invalid in [
            outside.to_string_lossy().into_owned(),
            "../x.png".into(),
            "temp.png".into(),
            format!("{}.tmp", uuid::Uuid::new_v4()),
        ] {
            row.content = invalid;
            assert!(!db.insert(row.clone()).unwrap());
        }
        let mut files = vec![];
        for ext in ["png", "jpg", "gif", "bmp", "webp"] {
            let name = format!("{}.{ext}", uuid::Uuid::new_v4());
            let file = images.join(&name);
            std::fs::write(&file, [1]).unwrap();
            row.content = file.to_string_lossy().into_owned();
            assert!(db.insert(row.clone()).unwrap());
            assert_eq!(
                db.db
                    .lock()
                    .query_row(
                        "SELECT content FROM clips ORDER BY id DESC LIMIT 1",
                        [],
                        |r| r.get::<_, String>(0)
                    )
                    .unwrap(),
                name
            );
            files.push(name);
        }
        db.favorite(1).unwrap();
        let duplicate = images.join(format!("{}.png", uuid::Uuid::new_v4()));
        row.content = duplicate.to_string_lossy().into_owned();
        row.source = "Copier".into();
        std::fs::write(&duplicate, [1]).unwrap();
        assert!(db.insert(row.clone()).unwrap());
        let first = db.fetch(vec![1]).unwrap().remove(0);
        assert!(first.favorite && first.source == "Copier" && !duplicate.exists());
        assert_eq!(db.cache.read().unwrap().rows.len(), files.len());
        std::fs::write(&duplicate, [2]).unwrap();
        assert!(db.insert(row.clone()).unwrap());
        assert_eq!(db.cache.read().unwrap().rows.len(), files.len() + 1);
        assert!(duplicate.exists());
        db.delete(vec![6]).unwrap();
        assert!(!duplicate.exists());
        std::os::unix::fs::symlink(&outside, &duplicate).unwrap();
        assert!(db.insert(row).is_err());
        std::fs::remove_file(&duplicate).unwrap();
        drop(db);
        let dest = root.path().join("live");
        std::fs::rename(stage, &dest).unwrap();
        let db = store(&dest);
        for item in db.list("".into(), "image".into(), false, false).unwrap() {
            assert_eq!(std::fs::read(item.content).unwrap(), [1]);
        }
        let first = dest.join("images").join(&files[0]);
        assert_eq!(
            db.fetch(vec![1]).unwrap()[0].content,
            first.to_string_lossy()
        );
        db.clear().unwrap();
        assert_eq!(std::fs::read_dir(&db.dir).unwrap().count(), 1);
        db.unlink([outside.clone(), first.clone()]).unwrap();
        assert!(outside.exists() && first.exists());
        db.delete(vec![1]).unwrap();
        assert!(!first.exists());
    }
    fn text_clip(text: &str) -> Clip {
        Clip {
            id: 0,
            kind: "text".into(),
            content: text.to_owned(),
            source: "Editor".into(),
            time: 0,
            favorite: false,
            size: 0,
            width: 0,
            height: 0,
        }
    }

    #[test]
    fn only_a_new_text_capture_can_prefill() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("clipboard.db").display().to_string();
        let db = ClipboardStore::new(path.clone()).unwrap();
        let capture = text_clip("Copied");
        assert!(db.insert(capture.clone()).unwrap());
        {
            let cache = db.cache.read().unwrap();
            let start = cache.copied.unwrap().at;
            let end = start + Duration::from_secs(3);
            assert_eq!(cache.prefill(end).as_deref(), Some("Copied"));
            assert_eq!(cache.prefill(end + Duration::from_millis(1)), None);
        }
        drop(db);
        let db = ClipboardStore::new(path).unwrap();
        assert_eq!(db.recently_copied(), None);
        db.touched(vec![1]).unwrap();
        assert_eq!(db.recently_copied(), None);
        assert!(db.insert(text_clip("Another")).unwrap());
        assert!(db.insert(capture.clone()).unwrap());
        assert_eq!(db.recently_copied().as_deref(), Some("Copied"));
        assert!(!db.insert(text_clip("password=discard")).unwrap());
        assert_eq!(db.recently_copied().as_deref(), Some("Copied"));
        db.touched(vec![2]).unwrap();
        assert_eq!(db.recently_copied(), None);
        assert!(db.insert(capture.clone()).unwrap());
        db.edit(1, "Edited".into()).unwrap();
        assert_eq!(db.recently_copied(), None);
        assert!(db.insert(capture).unwrap());
        db.clear().unwrap();
        assert_eq!(db.recently_copied(), None);
    }

    #[test]
    fn preview_is_the_first_200_characters_but_fetch_reads_the_full_value() {
        let db = ClipboardStore::new(":memory:".into()).unwrap();
        let body = format!("{}\r\n尾部标记", "😀文".repeat(100));
        let value = text_clip(&body);
        assert!(db.insert(value.clone()).unwrap());
        let preview = db
            .list("".into(), "all".into(), false, false)
            .unwrap()
            .remove(0);
        assert_eq!(preview.content, "😀文".repeat(100));
        assert!(db.matches("尾部标记", false).is_empty());
        assert_eq!(db.recently_copied(), Some(preview.content));
        assert_eq!(db.fetch(vec![preview.id]).unwrap()[0].content, body);
        assert!(db
            .insert(Clip {
                kind: "file".into(),
                content: "/tmp/file.txt".into(),
                ..value
            })
            .unwrap());
        assert_eq!(db.recently_copied(), None);
        assert_eq!(db.matches("[file]", true)[0].title, "[File] file.txt");
        assert_eq!(db.matches("[文件]", false)[0].title, "[文件] file.txt");
    }
    #[test]
    fn history() {
        let db = ClipboardStore::new(":memory:".into()).unwrap();
        let mut clip = text_clip("计算");
        clip.source = "测试".into();
        for ignored in ["   ", "\u{2601}", " token=private "] {
            assert!(!db
                .insert(Clip {
                    content: ignored.into(),
                    ..clip.clone()
                })
                .unwrap());
        }
        db.insert(Clip {
            content: " 计算\n".into(),
            ..clip.clone()
        })
        .unwrap();
        db.insert(clip.clone()).unwrap();
        assert_eq!(db.fetch(vec![1]).unwrap()[0].content, "计算");
        assert_eq!(db.cache.read().unwrap().rows.len(), 1);
        assert_eq!(db.matches("js", false).len(), 1);
        clip.source = "1Password".into();
        assert!(!db.insert(clip).unwrap());
        db.favorite(1).unwrap();
        db.edit(1, "abc".repeat(1000)).unwrap();
        db.clear().unwrap();
        assert_eq!(db.fetch(vec![1]).unwrap()[0].content.len(), 3000);
        assert_eq!(
            db.list("".into(), "all".into(), true, false).unwrap()[0]
                .content
                .len(),
            200
        );
        db.delete(vec![1]).unwrap();
        assert!(db.fetch(vec![1]).is_err());
    }
}
