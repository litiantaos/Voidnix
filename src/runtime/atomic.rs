//! 扩展共享的私有文件读写与同目录原子替换。
use std::ffi::{CStr, CString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const PRIVATE_MODE: u32 = 0o600;

pub(super) fn effective_uid() -> libc::uid_t {
    // SAFETY: geteuid 不接受参数，不访问调用方内存。
    unsafe { libc::geteuid() }
}

pub(super) fn is_private_file(meta: &Metadata, uid: libc::uid_t) -> bool {
    meta.is_file() && meta.nlink() == 1 && meta.uid() == uid
}

pub(crate) fn private_directory(meta: Metadata) -> io::Result<Metadata> {
    if meta.is_dir() && meta.uid() == effective_uid() {
        Ok(meta)
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

/// 不跟随链接，也不在管道上等待。打开前不能截断，文件身份以描述符为准。
fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    options
}

fn private_metadata(meta: Metadata) -> io::Result<Metadata> {
    if !is_private_file(&meta, effective_uid()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "配置不是当前用户的独立文件",
        ));
    }
    Ok(meta)
}

fn read_private(path: &Path) -> io::Result<String> {
    let mut file = private_options().read(true).open(path)?;
    private_metadata(file.metadata()?)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

pub(crate) fn read_optional(path: &Path) -> io::Result<Option<String>> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    match parent
        .symlink_metadata()
        .and_then(private_directory)
        .and_then(|_| read_private(path))
    {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 持锁后核对文件身份。超过上限时只在原描述符上截断，绝不按路径重开。
pub(crate) fn append_private(path: &Path, bytes: &[u8], limit: u64) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    private_directory(parent.symlink_metadata()?)?;
    let mut file = private_options()
        .append(true)
        .create(true)
        .mode(PRIVATE_MODE)
        .open(path)?;
    file.try_lock()?;
    let meta = private_metadata(file.metadata()?)?;
    let current = path.symlink_metadata()?;
    if meta.mode() & 0o7777 != PRIVATE_MODE || !same_file(&meta, &current) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if meta.len() > limit {
        file.set_len(0)?;
    }
    file.write_all(bytes)
}

/// 同目录导出时排他提交。只有名称冲突才重试，沿用写好的临时文件。
pub(crate) fn persist_unique(
    mut temp: tempfile::NamedTempFile,
    path: &Path,
) -> Result<PathBuf, String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 1_u64.. {
        let candidate = if n == 1 {
            path.to_owned()
        } else {
            path.with_file_name(format!("{stem} {n}{ext}"))
        };
        match temp.persist_noclobber(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error.to_string()),
        }
    }
    unreachable!()
}

pub fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    publish(path, content, false, || Ok(()))
}

fn check_target(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => Err("拒绝通过链接写入数据".into()),
        Ok(meta) => private_metadata(meta)
            .map(|_| ())
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("检查写入目标失败: {e}")),
    }
}

fn create_staged(dir: &File, name: &CStr) -> io::Result<(CString, File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let prefix = format!("{}.{}.", name.to_string_lossy(), std::process::id());
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
    loop {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = CString::new(format!("{prefix}{n}.tmp"))?;
        // SAFETY: 目录和文件名有效，O_CREAT 使用提升为 u32 的权限参数。
        let fd = unsafe { libc::openat(dir.as_raw_fd(), tmp.as_ptr(), flags, PRIVATE_MODE) };
        if fd >= 0 {
            // SAFETY: 新描述符只在这里交给 File 管理。
            return Ok((tmp, unsafe { File::from_raw_fd(fd) }));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
}

// 目录即使被移走，也只认原目录内指向本次打开文件的条目。
fn still_staged(dir: &File, name: &CStr, meta: &Metadata) -> bool {
    let mut entry = std::mem::MaybeUninit::<libc::stat>::uninit();
    let flags = libc::AT_SYMLINK_NOFOLLOW;
    // SAFETY: 目录和文件名在调用期间有效，仅在 fstatat 成功后读取结果。
    unsafe {
        if libc::fstatat(dir.as_raw_fd(), name.as_ptr(), entry.as_mut_ptr(), flags) != 0 {
            return false;
        }
        let entry = entry.assume_init();
        (entry.st_dev as u64, entry.st_ino) == (meta.dev(), meta.ino())
    }
}

pub(super) fn publish<E: From<String>>(
    path: &Path,
    content: &str,
    create_only: bool,
    check: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let name = path.file_name().ok_or_else(|| "无效的文件名".to_owned())?;
    let target = CString::new(name.as_bytes()).map_err(|e| e.to_string())?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    let write_error = |e| format!("写入文件失败: {e}");
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(parent)
        .map_err(write_error)?;
    let directory = dir
        .metadata()
        .and_then(private_directory)
        .map_err(write_error)?;
    check_target(path)?;

    let fd = dir.as_raw_fd();
    let (tmp, mut file) =
        create_staged(&dir, &target).map_err(|e| format!("创建临时文件失败: {e}"))?;
    let result = (|| {
        file.write_all(content.as_bytes()).map_err(write_error)?;
        check()?;
        let current = parent
            .symlink_metadata()
            .and_then(private_directory)
            .map_err(write_error)?;
        let staged = file
            .metadata()
            .and_then(private_metadata)
            .map_err(write_error)?;
        if !same_file(&directory, &current) || !still_staged(&dir, &tmp, &staged) {
            return Err("写入目录或临时文件已被替换".to_owned().into());
        }
        check_target(path)?;
        // 首次创建由内核保证不覆盖检查后出现的同名文件。
        let flags = if create_only { libc::RENAME_EXCL } else { 0 };
        // SAFETY: 两个名称都是原目录内的单个文件名，目录在提交期间保持打开。
        if unsafe { libc::renameatx_np(fd, tmp.as_ptr(), fd, target.as_ptr(), flags) } != 0 {
            return Err(write_error(io::Error::last_os_error()).into());
        }
        Ok(())
    })();
    if result.is_err()
        && file
            .metadata()
            .is_ok_and(|meta| still_staged(&dir, &tmp, &meta))
    {
        // SAFETY: 目录和临时文件名仍有效，且已核对条目身份。
        unsafe { libc::unlinkat(fd, tmp.as_ptr(), 0) };
    }
    result
}

/// 计算文件 sha256（十六进制小写）。proxy/video binary 校验共用。
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 16384];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let hash = hasher.finalize();
    Ok(hash.iter().map(|b| format!("{:02x}", b)).collect())
}
