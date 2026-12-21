//! 验签后的应用包只接受一个普通目录树。只写新文件，不还原存档的权限、所有者和链接。
use super::*;
use flate2::read::GzDecoder;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

fn extract(input: impl Read, root: &Path) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind::InvalidData};
    let mut archive = tar::Archive::new(GzDecoder::new(input));
    let mut left = LIMIT;
    let prefix = Path::new("Voidnix.app/Contents");
    for (i, item) in archive.entries()?.enumerate() {
        let mut entry = item?;
        let path = entry.path()?.into_owned();
        if i >= 2048
            || path.as_os_str().len() > 1024
            || !path.components().all(|v| matches!(v, Component::Normal(_)))
            || (!path.starts_with(prefix) && path != Path::new("Voidnix.app"))
        {
            return Err(Error::new(InvalidData, "更新包路径无效"));
        }
        let at = root.join(&path);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(at)?;
            continue;
        }
        if !kind.is_file() || path == Path::new("Voidnix.app") {
            return Err(Error::new(InvalidData, "更新包只接受常规文件"));
        }
        left = left
            .checked_sub(entry.size())
            .ok_or_else(|| Error::new(InvalidData, "解压大小超限"))?;
        fs::create_dir_all(at.parent().unwrap())?;
        let mode = if path.starts_with("Voidnix.app/Contents/MacOS") {
            0o755
        } else {
            0o644
        };
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(mode)
            .open(at)?;
        if std::io::copy(&mut entry, &mut file)? != entry.size() {
            return Err(Error::new(InvalidData, "更新包文件不完整"));
        }
    }
    let contents = root.join(prefix);
    for required in [
        "Info.plist",
        "MacOS/NativeLauncher",
        "MacOS/Updater",
        "_CodeSignature/CodeResources",
    ] {
        if !contents.join(required).is_file() {
            return Err(Error::new(InvalidData, "更新包不完整"));
        }
    }
    Ok(())
}

pub(super) fn unpack(package: &Path, directory: &Path, signature: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(package)
        .map_err(|e| e.to_string())?;
    let stat = file.metadata().map_err(|e| e.to_string())?;
    if !stat.is_file() || stat.len() > LIMIT {
        return Err("下载文件无效".into());
    }
    let (key, sig) = credentials(signature)?;
    let mut verify = key.verify_stream(&sig).map_err(|e| e.to_string())?;
    let mut bytes = [0; 64 * 1024];
    let mut left = stat.len();
    loop {
        let n = file.read(&mut bytes).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        left = left.checked_sub(n as u64).ok_or("下载文件已改变")?;
        verify.update(&bytes[..n]);
    }
    if left != 0 {
        return Err("下载文件不完整".into());
    }
    verify.finalize().map_err(|_| "更新签名无效")?;
    file.rewind().map_err(|e| e.to_string())?;
    let scratch = tempfile::tempdir_in(directory).map_err(|e| e.to_string())?;
    extract(file, scratch.path()).map_err(|e| e.to_string())?;
    let app = directory.join("Voidnix.app");
    if app.try_exists().map_err(|e| e.to_string())? {
        return Err("暂存目标已存在".into());
    }
    fs::rename(scratch.path().join("Voidnix.app"), app).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use tar::{Builder, EntryType, Header};
    fn pack(files: &[(&str, EntryType)]) -> Vec<u8> {
        let gz = GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = Builder::new(gz);
        for (name, kind) in files {
            let mut h = Header::new_gnu();
            h.set_size(1);
            h.set_entry_type(*kind);
            h.set_mode(0o6777);
            if !kind.is_file() {
                h.set_link_name("elsewhere").unwrap();
            }
            h.set_cksum();
            builder.append_data(&mut h, name, &b"x"[..]).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }
    #[test]
    fn tree_is_bounded_and_links_are_rejected() {
        use EntryType::{Link, Regular, Symlink};
        let files = [
            ("Voidnix.app/Contents/Info.plist", Regular),
            ("Voidnix.app/Contents/MacOS/NativeLauncher", Regular),
            ("Voidnix.app/Contents/MacOS/Updater", Regular),
            ("Voidnix.app/Contents/_CodeSignature/CodeResources", Regular),
        ];
        let dir = tempfile::tempdir().unwrap();
        extract(pack(&files).as_slice(), dir.path()).unwrap();
        use std::os::unix::fs::PermissionsExt;
        for (name, _) in files {
            let mode = fs::metadata(dir.path().join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777;
            assert_eq!(
                mode,
                if name.contains("/MacOS/") {
                    0o755
                } else {
                    0o644
                }
            );
        }
        for extra in [
            ("outside", Regular),
            ("Voidnix.app/Contents/link", Symlink),
            ("Voidnix.app/Contents/link", Link),
            files[0],
        ] {
            let mut invalid = files.to_vec();
            invalid.push(extra);
            let dir = tempfile::tempdir().unwrap();
            assert!(extract(pack(&invalid).as_slice(), dir.path()).is_err());
            assert!(!dir.path().join("outside").exists());
        }
        assert!(extract(pack(&[]).as_slice(), dir.path().join("empty").as_path()).is_err());
    }
}
