use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");

    println!("cargo:rerun-if-changed=build.rs");
    // cargo 1.46+ 自动追踪 #[path] 引用的文件（extensions.rs 中已声明），
    // 无需 rerun-if-changed=../extensions——那会导致修改任意扩展文件都重跑 build.rs，
    // 连带 zsh-autosuggestions binary target 被重链接覆盖。
    // 仅补充 cargo 不自动追踪的 include_bytes!/include_str! 引用：
    println!("cargo:rerun-if-changed=../public/bar_icon.png");

    // tauri_build::build() 在编译期校验 tauri.conf.json 的 bundle.resources 文件存在。
    // debug 编译（cargo test/check/tauri dev）不走 beforeBuildCommand，release binary 不存在，
    // 此处创建空占位让校验通过；release 链路由 beforeBuildCommand 编译真实 binary 覆盖。
    // is_non_empty_binary（mod.rs）确保空占位不会被 install_bin 误部署。
    let zsh_bin = Path::new("target/release/zsh-autosuggestions");
    if !zsh_bin.exists() {
        let _ = std::fs::create_dir_all("target/release");
        let _ = std::fs::write(zsh_bin, "");
    }

    // 仅在 macOS 目标上编译原生桥接静态库
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        build_screenshot_overlay(&out_dir);
        build_screen_recorder(&out_dir);
        link_skylight();
        link_service_management();
        link_iokit();
    }

    tauri_build::build()
}

/// 编译 ObjC++ 桥为静态库（clang++ `-fobjc-arc -fmodules -std=c++17`，ar 归档），
/// 链接指定 frameworks。各桥独立归档 / 独立 `-mmacosx-version-min`，互不牵制：
/// 截图桥 11.0（CALayer 背景层），录屏桥 15.0（SCRecordingOutput 最低版本）。
fn compile_objcxx(out_dir: &str, mm_src: &str, name: &str, min_version: &str, frameworks: &[&str]) {
    let mm_obj = Path::new(out_dir).join(format!("{name}.o"));
    let lib_path = Path::new(out_dir).join(format!("lib{name}.a"));

    let compile = Command::new("clang++")
        .args([
            "-c",
            "-fobjc-arc",
            "-fmodules",
            "-std=c++17",
            &format!("-mmacosx-version-min={min_version}"),
            "-o",
            mm_obj.to_str().unwrap(),
            mm_src,
        ])
        .status()
        .unwrap_or_else(|e| panic!("failed to invoke clang++ for {mm_src}: {e}"));
    assert!(compile.success(), "clang++ failed to compile {mm_src}");

    let _ = std::fs::remove_file(&lib_path);
    let ar = Command::new("ar")
        .args(["rcs", lib_path.to_str().unwrap(), mm_obj.to_str().unwrap()])
        .status()
        .unwrap_or_else(|e| panic!("failed to invoke ar for lib{name}.a: {e}"));
    assert!(ar.success(), "ar failed to archive lib{name}.a");

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static={name}");
    for fw in frameworks {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    println!("cargo:rerun-if-changed={mm_src}");
}

/// native/screenshot_overlay.mm → libscreenshot_overlay.a：CALayer 直贴 CGImage 的
/// 工业级背景层桥（替代 PNG/JPEG 编码 + WebView img 加载）。
fn build_screenshot_overlay(out_dir: &str) {
    compile_objcxx(
        out_dir,
        "../extensions/screenshot/native/screenshot_overlay.mm",
        "screenshot_overlay",
        "11.0",
        &["QuartzCore", "ImageIO"],
    );
}

/// native/record.mm → libscreen_recorder.a：录屏桥（ScreenCaptureKit +
/// SCRecordingOutput 直写 MP4）。
fn build_screen_recorder(out_dir: &str) {
    compile_objcxx(
        out_dir,
        "../extensions/screenshot/native/record.mm",
        "screen_recorder",
        "15.0",
        &["ScreenCaptureKit", "AVFoundation", "CoreMedia"],
    );
}

/// 链接 macOS 私有 framework SkyLight（用于 Space 迁移私有 API）。
/// SkyLight 不在标准 framework 搜索路径，需显式指定 /System/Library/PrivateFrameworks。
/// `tauri.conf.json` 已声明 `macOSPrivateApi: true`，项目本就走私有 API 路径。
fn link_skylight() {
    println!("cargo:rustc-link-search=framework=/System/Library/PrivateFrameworks");
    println!("cargo:rustc-link-lib=framework=SkyLight");
}

/// 链接 ServiceManagement.framework（SMAppService：注册主 app 为系统 Login Item，
/// 开机自启）。必须经 build.rs 显式链接——若仅在空 extern 块上挂 `#[link]`，
/// 链接器无符号需解析会忽略指令，framework 不进 LC_LOAD_DYLIB，运行时拿到的
/// SMAppService 类缺方法实现（`+[SMAppService mainApp]` 触发 unrecognized selector）。
fn link_service_management() {
    println!("cargo:rustc-link-lib=framework=ServiceManagement");
}

/// 链接 IOKit.framework（IOPMAssertion 显示空闲睡眠豁免）。IORegistry 的
/// 合盖检测此前靠 Tauri 依赖间接解析到 IOKit；这里显式声明，避免新增的
/// IOPMAssertion 符号在链接器裁剪/依赖变化后变成未定义引用。
fn link_iokit() {
    println!("cargo:rustc-link-lib=framework=IOKit");
}
