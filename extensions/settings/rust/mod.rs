//! 宿主偏好的菜单入口。目录和可清理的命令来自应用装配。
use crate::runtime::{
    blocking,
    shell_rc::{self, StartupCommand, StartupError},
    ServiceResult,
};

#[uniffi::export]
pub async fn clear_injections(
    home: String,
    commands: Vec<StartupCommand>,
    english: bool,
) -> ServiceResult<Vec<String>> {
    blocking(move || {
        shell_rc::clear_injections(std::path::Path::new(&home), &commands).map_err(|e| match e {
            StartupError::Unknown { file } if english => {
                format!("Unknown Voidnix marker in {file}")
            }
            StartupError::Modified { file } if english => {
                format!("Missing or modified Voidnix command in {file}")
            }
            _ => e.to_string(),
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn commands() -> Vec<StartupCommand> {
        ["sample", "example"]
            .map(|scope| StartupCommand {
                scope: scope.into(),
                body: format!("source {scope}"),
            })
            .into()
    }

    #[tokio::test]
    async fn isolated_rc_files_keep_user_content() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().to_string();
        let rc = root.path().join(".zshrc");
        fs::write(&rc, "export A=1\n\n# voidnix sample\nsource sample\n\n").unwrap();
        let profile = root.path().join(".zprofile");
        fs::write(&profile, "# voidnix example\nsource example\n\n").unwrap();
        assert_eq!(
            clear_injections(home.clone(), commands(), false)
                .await
                .unwrap()
                .len(),
            2
        );
        assert!(fs::read_to_string(&profile).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&rc).unwrap(), "export A=1\n");
        assert!(clear_injections(home, commands(), false)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn cleanup_reports_the_file_without_echoing_user_commands() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().to_string();
        for (scope, reason) in [("other", "Unknown"), ("sample", "modified")] {
            fs::write(
                root.path().join(".zprofile"),
                format!("# voidnix {scope}\nexport KEEP=1"),
            )
            .unwrap();
            let error = clear_injections(home.clone(), commands(), true)
                .await
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(reason) && error.contains(".zprofile") && !error.contains("KEEP")
            );
        }
    }

    #[test]
    fn reject_linked_profiles() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let rc = home.join(".zshrc");
        let real = home.join("managed");
        let contents = "# voidnix sample\nsource sample\n";
        fs::write(&real, contents).unwrap();
        std::os::unix::fs::symlink(&real, &rc).unwrap();
        assert!(shell_rc::clear_injections(home, &commands()).is_err());
        assert!(rc.is_symlink());
        assert_eq!(fs::read_to_string(real).unwrap(), contents);
    }
}
