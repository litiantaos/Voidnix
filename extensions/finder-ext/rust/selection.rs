//! 两个入口共用访达的系统查询、路径校验和无覆盖文件创建。
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn open_with_apps_inner(path: &str) -> Result<Vec<String>, String> {
    // 入参来自 finder_selected_paths（已经 path_guard 校验）；此处仅存在性防抖，
    // 不走 path_guard——/System 下选中的文件同样有推荐应用
    let p = PathBuf::from(path);
    if !p.is_absolute() || !p.exists() {
        return Ok(vec![]);
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSString, NSURL};
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let apps = NSWorkspace::sharedWorkspace().URLsForApplicationsToOpenURL(&url);
        Ok(apps
            .iter()
            .filter_map(|u| u.path())
            .map(|p| normalize_ls_path(&p.to_string()))
            .filter(|s| !s.is_empty() && !is_finder_app(s))
            .collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(vec![])
    }
}

/// Cryptexes 投影路径归一化：LS 对系统应用（cryptex 卷内容）返回
/// `/System/Volumes/Preboot/Cryptexes/App/System/...` 投影路径，与应用枚举
/// （search_apps 的 `/System/...`）不一致，直接返回会致前端 join 失败、
/// 系统应用候选（TextEdit/Preview 等）被静默剔除。剥前缀还原常规路径；
/// 还原后不存在（非 System firmlink 内容）则保留原路径。
fn normalize_ls_path(path: &str) -> String {
    const CRYPTEX_PREFIX: &str = "/System/Volumes/Preboot/Cryptexes/App";
    if let Some(rest) = path.strip_prefix(CRYPTEX_PREFIX) {
        if Path::new(rest).exists() {
            return rest.to_string();
        }
    }
    path.to_string()
}

fn is_finder_app(path: &str) -> bool {
    path == "/System/Library/CoreServices/Finder.app"
}

// ── Finder 上下文 ──────────────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize, uniffi::Record)]
pub struct FinderContext {
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub target: String,
}

pub(super) fn finder_context() -> Result<FinderContext, String> {
    const SCRIPT: &str = r#"
ObjC.import('Foundation');
function run() {
  var finder = Application('Finder');
  var paths = [];
  // 读取失败必须回传给调用方，只有真实空选区才能回退到窗口目录。
  var sel = finder.selection();
  for (var i = 0; i < sel.length; i++) {
    var u = sel[i].url();
    var p = u && $.NSURL.URLWithString(u).path;
    if (!p) throw Error('选中项没有可用路径');
    paths.push(ObjC.unwrap(p));
  }
  var target = '';
  try {
    if (finder.finderWindows.length > 0) {
      var t = finder.finderWindows[0].target();
      var tu = t.url();
      if (tu) {
        var tp = $.NSURL.URLWithString(tu).path;
        if (tp) target = ObjC.unwrap(tp);
      }
    }
  } catch (e) {}
  return JSON.stringify({ paths: paths, target: target });
}
"#;

    let output = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", SCRIPT])
        .output()
        .map_err(|e| format!("osascript 调用失败: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        if err.contains("not allowed") || err.contains("(-1743)") || err.contains("1002") {
            return Err("需要授权 Voidnix 控制访达（系统设置 → 隐私与安全性 → 自动化）".into());
        }
        let msg = err.trim();
        return Err(format!(
            "读取访达上下文失败: {}",
            if msg.is_empty() { "未知错误" } else { msg }
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let raw = stdout.trim();
    if raw.is_empty() {
        return Ok(FinderContext::default());
    }

    serde_json::from_str(raw).map_err(|e| format!("解析访达上下文失败: {e}"))
}

pub(super) fn validate_path(path: &Path) -> bool {
    crate::platform::path_guard::validate(path)
}

pub(super) fn handle_open_terminal(paths: &[String], target: &str) -> Result<(), String> {
    let dir = if let Some(raw) = paths.first() {
        let p = PathBuf::from(raw);
        if !validate_path(&p) {
            return Err("路径不安全".into());
        }
        if p.is_dir() {
            p
        } else {
            p.parent()
                .map(|x| x.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        }
    } else if !target.is_empty() {
        let pb = Path::new(target);
        if !validate_path(pb) {
            return Err("路径不安全".into());
        }
        let resolved = pb.canonicalize().unwrap_or_else(|_| pb.to_path_buf());
        if resolved.is_dir() {
            resolved
        } else {
            resolved
                .parent()
                .map(|x| x.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        }
    } else {
        return Err("无可用目录（请打开访达窗口或选中项目）".into());
    };

    let status = crate::platform::process::open_command()
        .args(["-b", "com.apple.Terminal", dir.to_string_lossy().as_ref()])
        .status()
        .map_err(|e| format!("打开终端失败: {e}"))?;
    if !status.success() {
        return Err("打开终端失败".into());
    }
    Ok(())
}

/// open_with 应用路径专用校验：绝对路径 + .app 后缀 + 存在。
/// 不经 path_guard——系统内置应用在 /System/Applications（path_guard 拦 /System 前缀），
/// 启动交 LaunchServices（`open -a`）无文件系统写，且路径源自应用枚举缓存而非用户输入。
fn validate_app_path(raw: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(raw);
    if !p.is_absolute() {
        return Err("应用路径须为绝对路径".into());
    }
    if p.extension().and_then(|e| e.to_str()) != Some("app") {
        return Err("不是有效的应用".into());
    }
    if !p.is_dir() {
        return Err("应用不存在或已卸载".into());
    }
    Ok(p)
}

/// 用指定应用打开访达选中项（多选全部打开，语义同访达「打开方式」多选）；
/// 无选中回退当前窗口目标目录（与 copy_path / open_terminal 一致）。
pub(super) fn handle_open_with(
    paths: &[String],
    target: &str,
    app_path: &str,
) -> Result<(), String> {
    let app = validate_app_path(app_path)?;

    let targets: Vec<String> = if !paths.is_empty() {
        let valid: Vec<String> = paths
            .iter()
            .filter(|p| validate_path(Path::new(p.as_str())))
            .cloned()
            .collect();
        if valid.is_empty() {
            return Err("未选中任何项目".into());
        }
        valid
    } else if !target.is_empty() {
        if !validate_path(Path::new(target)) {
            return Err("路径不安全".into());
        }
        vec![target.to_string()]
    } else {
        return Err("无可用目录（请打开访达窗口或选中项目）".into());
    };

    let mut cmd = crate::platform::process::open_command();
    cmd.arg("-a").arg(&app);
    for t in &targets {
        cmd.arg(t);
    }
    let status = cmd.status().map_err(|e| format!("打开失败: {e}"))?;
    if !status.success() {
        return Err("打开失败".into());
    }
    Ok(())
}

/// 校验并清洗文件名（单层名，禁止路径分隔）。
fn sanitize_filename(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("文件名不能为空".into());
    }
    if name == "." || name == ".." {
        return Err("非法文件名".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("文件名不能包含路径分隔符".into());
    }
    // macOS 允许冒号在 POSIX 层，但 Finder 显示易混，直接拒
    if name.contains(':') {
        return Err("文件名不能包含冒号".into());
    }
    if name.len() > 255 {
        return Err("文件名过长".into());
    }
    Ok(name.to_string())
}

pub(super) fn create_named_file(target: &str, file_name: &str) -> Result<PathBuf, String> {
    if target.is_empty() {
        return Err("无可用目录（请打开访达窗口）".into());
    }
    let pb = Path::new(target);
    if !validate_path(pb) {
        return Err("路径不安全".into());
    }
    let dir = pb.canonicalize().unwrap_or_else(|_| pb.to_path_buf());
    if !dir.is_dir() {
        return Err("当前目标不是文件夹".into());
    }

    let base = sanitize_filename(file_name)?;
    // 冲突时 Untitled.txt → Untitled 2.txt
    let (stem, ext) = split_stem_ext(&base);
    let mut counter: u32 = 0;
    loop {
        counter += 1;
        if counter > 10_000 {
            return Err("新建文件失败：命名冲突过多".into());
        }
        let filename = if counter == 1 {
            base.clone()
        } else if ext.is_empty() {
            format!("{stem} {counter}")
        } else {
            format!("{stem} {counter}.{ext}")
        };
        let path = dir.join(&filename);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建文件失败: {e}")),
        }
    }
}

fn split_stem_ext(name: &str) -> (String, String) {
    if let Some((s, e)) = name.rsplit_once('.') {
        if !s.is_empty() && !e.is_empty() && !e.contains(' ') {
            return (s.to_string(), e.to_string());
        }
    }
    (name.to_string(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_names_do_not_overwrite_files_or_links() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        let target = path.to_str().unwrap();
        for name in ["", "  ", ".", "..", "a/b", "x:y", "nul\0", &"字".repeat(86)] {
            assert!(create_named_file(target, name).is_err());
        }
        let first = create_named_file(target, " 笔记.txt ").unwrap();
        std::fs::write(&first, b"keep").unwrap();
        std::os::unix::fs::symlink(&first, path.join("笔记 2.txt")).unwrap();
        assert_eq!(
            create_named_file(target, "笔记.txt").unwrap(),
            path.join("笔记 3.txt")
        );
        assert_eq!(std::fs::read(first).unwrap(), b"keep");
        assert_eq!(
            create_named_file(target, ".env").unwrap(),
            path.join(".env")
        );
        assert_eq!(
            create_named_file(target, ".env").unwrap(),
            path.join(".env 2")
        );
    }

    #[test]
    fn open_with_apps_nonexistent_path_returns_empty() {
        assert!(open_with_apps_inner("/definitely/not/here/voidnix")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn finder_app_filter() {
        assert!(is_finder_app("/System/Library/CoreServices/Finder.app"));
        assert!(!is_finder_app("/Applications/Visual Studio Code.app"));
    }

    #[test]
    fn ls_path_normalization() {
        // Cryptexes 投影路径还原常规路径（System firmlink 内容存在）
        let sys = "/System/Applications";
        if Path::new(sys).is_dir() {
            assert_eq!(
                normalize_ls_path(
                    "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Notes.app"
                ),
                "/System/Applications/Notes.app"
            );
        }
        // 非 Cryptexes 前缀原样返回；还原后不存在也保留原路径
        assert_eq!(
            normalize_ls_path("/Applications/Visual Studio Code.app"),
            "/Applications/Visual Studio Code.app"
        );
        assert_eq!(
            normalize_ls_path("/System/Volumes/Preboot/Cryptexes/App/Not/Here.app"),
            "/System/Volumes/Preboot/Cryptexes/App/Not/Here.app"
        );
    }

    #[test]
    fn app_path_validation() {
        // 相对路径拒绝
        assert!(validate_app_path("Applications/X.app").is_err());
        // 非 .app 后缀拒绝
        assert!(validate_app_path("/Applications/readme.txt").is_err());
        // 不存在的 .app 拒绝
        assert!(validate_app_path("/Applications/VoidnixNotHere9999.app").is_err());
        // 存在的 .app 目录放行
        let dir = std::env::temp_dir().join("voidnix-fw-app-validate.app");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(validate_app_path(dir.to_str().unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        // 系统内置应用放行（/System 前缀不经 path_guard，见函数注释）
        let sys = Path::new("/System/Applications");
        if sys.is_dir() {
            let sample = std::fs::read_dir(sys)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .expect("系统应用目录应含 .app");
            assert!(validate_app_path(sample.to_str().unwrap()).is_ok());
        }
    }
}
