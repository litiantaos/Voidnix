//! 编码器只碰同目录私有临时文件。成功才提交，重名、取消和失败不伤原文件。
use std::path::{Path, PathBuf};

pub(super) struct Output {
    pub path: PathBuf,
    pub stage: tempfile::TempPath,
}
impl Output {
    pub fn new(path: PathBuf) -> Result<Self, String> {
        let parent = path.parent().ok_or("输出目录无效")?;
        if path.symlink_metadata().is_ok() {
            return Err("输出文件已存在，请更换文件名".into());
        }
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .ok_or("输出路径缺少扩展名")?;
        let stage = tempfile::Builder::new()
            .prefix(".voidnix-")
            .suffix(&format!(".{extension}"))
            .tempfile_in(parent)
            .map_err(|e| format!("无法在目标目录创建临时文件：{e}"))?
            .into_temp_path();
        Ok(Self { path, stage })
    }
    pub fn validate(path: &Path) -> Result<(), String> {
        let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err("输出文件为空".into());
        }
        Ok(())
    }
    pub fn commit(self) -> Result<String, String> {
        Self::validate(&self.stage)?;
        self.stage
            .persist_noclobber(&self.path)
            .map_err(|e| format!("保存失败：{e}"))?;
        Ok(self.path.to_string_lossy().into_owned())
    }
    pub fn temp(&self) -> &Path {
        &self.stage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abort_and_concurrent_creation_leave_no_unowned_changes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("output.mp4");
        let out = Output::new(file.clone()).unwrap();
        std::fs::write(out.temp(), b"partial").unwrap();
        drop(out);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        let out = Output::new(file.clone()).unwrap();
        std::fs::write(out.temp(), b"complete").unwrap();
        std::fs::write(&file, b"user").unwrap();
        assert!(out.commit().is_err());
        assert!(Output::new(file.clone()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"user");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
