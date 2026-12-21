//! 宿主偏好的菜单入口。目录来自应用装配，验证与独立预览仅可处理各自的副本。
use crate::runtime::{blocking, shell_rc, ServiceResult};

#[uniffi::export]
pub async fn clear_injections(home: String) -> ServiceResult<Vec<String>> {
    blocking(move || shell_rc::clear_injections(std::path::Path::new(&home))).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn isolated_rc_files_keep_user_content() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().to_string();
        let rc = root.path().join(".zshrc");
        fs::write(&rc, "export A=1\n").unwrap();
        shell_rc::upsert_block(&rc, "sample", "source sample").unwrap();
        let profile = root.path().join(".zprofile");
        shell_rc::upsert_block(&profile, "example", "source example").unwrap();
        assert_eq!(clear_injections(home.clone()).await.unwrap().len(), 2);
        assert!(fs::read_to_string(&profile).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&rc).unwrap(), "export A=1\n");
        assert!(clear_injections(home).await.unwrap().is_empty());
    }

    #[test]
    fn reject_linked_profiles() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let rc = home.join(".zshrc");
        let real = home.join("managed");
        fs::write(&real, "# voidnix sample\nsource sample\n").unwrap();
        std::os::unix::fs::symlink(&real, &rc).unwrap();
        assert!(shell_rc::clear_injections(home).is_err());
        assert!(rc.is_symlink());
        assert!(shell_rc::has_marker(
            &fs::read_to_string(real).unwrap(),
            "sample"
        ));
    }
}
