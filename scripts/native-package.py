#!/usr/bin/env python3
"""原生打包器。生成并校验签名应用、更新归档和磁盘映像。"""
from __future__ import annotations

import argparse
import base64
import ctypes
import hashlib
import http.server
import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
from pathlib import Path

from signing import bundle_ids, sign_archive, test_keys

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / ".native"
SOURCE = OUT / "Native Candidate.app"
VERIFY = OUT / "Native Verify.app/Contents/MacOS/NativeLauncher"
TEAM = "NB22FJ9QD3"
ACCESS = ROOT / "src/app/macos/Native.entitlements"
PARTS = {"NativeLauncher", "VisionReader", "Foreground", "Updater", "zsh-autosuggestions"}
ARCH = {"arm64": "aarch64", "x86_64": "x86_64"}[platform.machine()]
TARGET = f"darwin-{ARCH}-native"
CONFIG = json.loads((ROOT / "assets/release.json").read_bytes())
IDS = bundle_ids()
VERSION = json.loads((ROOT / "package.json").read_bytes())["version"]
NAME = f"Voidnix-{VERSION}-{TARGET}"
ENV = {name: value for name, value in os.environ.items()
       if name in ("PATH", "LANG", "USER", "HOME", "LOGNAME", "TMPDIR", "DEVELOPER_DIR")}
sys.path.insert(0, str(OUT / "dmg-tools"))


def ensure(ok, message):
    if not ok:
        raise ValueError(message)


def run(*args, env=ENV, timeout=120):
    result = subprocess.run(args, cwd=ROOT, env=env,
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout)
    if result.returncode:
        print((result.stdout + result.stderr).decode(errors="replace")[-1000:], file=sys.stderr)
        raise RuntimeError(f"{Path(args[0]).name} 返回 {result.returncode}")
    return result.stdout + result.stderr


def deployment(text: str) -> tuple[int, ...]:
    major, minor, patch = (text.split(".") + ["0", "0"])[:3]
    return int(major), int(minor), int(patch)


def verify_codesign(app: Path, trial: bool):
    run("/usr/bin/codesign", "--verify", "--deep", "--strict", app)
    mac = app / "Contents/MacOS"
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    ensure(info["CFBundleIdentifier"] == IDS["trial" if trial else "release"], "签名应用标识不匹配")
    minimum = info["LSMinimumSystemVersion"]
    ensure(info.get("NSMicrophoneUsageDescription") and info.get("NSAppleEventsUsageDescription"),
           "缺少麦克风或访达用途说明")
    permissions = plistlib.loads(ACCESS.read_bytes())
    ensure({p.name for p in mac.iterdir()} == PARTS, "随包可执行文件缺失或多余")
    for target in [app] + [mac / name for name in sorted(PARTS)]:
        dump = run("/usr/bin/codesign", "-dvv", target).decode()
        ensure(re.search(r"^CodeDirectory .+[(,]runtime[,)]", dump, re.MULTILINE),
               f"{target.name} 未启用加固运行时")
        if not trial:
            ensure(f"TeamIdentifier={TEAM}\n" in dump, "正式产物的签名团队不匹配")
        if target != app:
            raw = subprocess.check_output(
                ["/usr/bin/codesign", "-d", "--xml", "--entitlements", "-", target],
                stderr=subprocess.PIPE, env=ENV, timeout=20)
            actual = plistlib.loads(raw) if raw else {}
            ensure(actual == (permissions if target.name == "NativeLauncher" else {}),
                   f"{target.name} 的签名权限与预期不符")
            linked = run("/usr/bin/otool", "-L", target).splitlines()[1:]
            ensure(linked and all(line.strip().startswith((b"/System/Library/", b"/usr/lib/"))
                                  and b"WebKit.framework" not in line for line in linked),
                   "存在未允许的动态库依赖")
            build = run("/usr/bin/xcrun", "vtool", "-show-build", "-arch", platform.machine(), target).decode()
            version = re.search(r"^\s*platform\s+MACOS\s+minos\s+([0-9.]+)$", build, re.MULTILINE)
            ensure(version and deployment(version.group(1)) <= deployment(minimum),
                   f"{target.name} 不能在应用声明的 macOS {minimum} 上运行")


def sign(app: Path, trial: bool, profile: str | None):
    identity = "-" if trial else os.environ["APPLE_SIGNING_IDENTITY"]
    plist = app / "Contents/Info.plist"
    info = plistlib.loads(plist.read_bytes())
    ensure(info["CFBundleIdentifier"] == IDS["candidate"]
           and info["CFBundleShortVersionString"] == VERSION, "来源并非当前版本的原生候选包")
    info["CFBundleIdentifier"] = IDS["trial" if trial else "release"]
    info["CFBundleVersion"] = VERSION
    plist.write_bytes(plistlib.dumps(info))
    mac = app / "Contents/MacOS"
    for target in [mac / s for s in sorted(PARTS - {"NativeLauncher"})] + [app]:
        access = ["--entitlements", ACCESS] if target == app else []
        run("/usr/bin/codesign", "--force", "--options", "runtime", *access,
            "--timestamp" if profile else "--timestamp=none", "--sign", identity, target)
    verify_codesign(app, trial)
    if profile:
        ensure(b"Authority=Developer ID Application" in run("/usr/bin/codesign", "-dvv", app),
               "公证要求 Developer ID Application 证书")
        with tempfile.TemporaryDirectory() as temp:
            package = Path(temp) / "app.zip"
            run("/usr/bin/ditto", "-c", "-k", "--keepParent", app, package)
            run("/usr/bin/xcrun", "notarytool", "submit", package, "--keychain-profile", profile,
                "--wait", timeout=3600)
            run("/usr/bin/xcrun", "stapler", "staple", app)
            run("/usr/bin/xcrun", "stapler", "validate", app)
            verify_codesign(app, False)


def image(app: Path, output: Path, trial: bool):
    import dmgbuild
    from ds_store import DSStore

    cfg = CONFIG["dmg"]
    art = ROOT / cfg["background"]
    point = lambda key: (cfg[key]["x"], cfg[key]["y"])
    bounds = (point("windowPosition"), (cfg["windowSize"]["width"], cfg["windowSize"]["height"]))
    locations = {"Voidnix.app": point("appPosition"), "Applications": point("applicationFolderPosition")}
    dmgbuild.build_dmg(str(output), "Voidnix Trial" if trial else "Voidnix", settings={
        "format": "UDZO", "files": [str(app)], "symlinks": {"Applications": "/Applications"},
        "window_rect": bounds, "background": str(art), "icon_locations": locations,
        "icon_size": cfg["iconSize"], "show_status_bar": False, "show_pathbar": False, "show_toolbar": False,
        "show_sidebar": False, "default_view": "icon-view",
    })
    run("/usr/bin/hdiutil", "verify", output)
    # 指定私有挂载点，始终按该路径卸载。系统警告不会与 plist 输出混在一起。
    mount = Path(tempfile.mkdtemp(prefix="voidnix-native-check-"))
    try:
        run("/usr/bin/hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
            "-mountpoint", mount, output)
        ensure(mount.is_mount(), "未找到磁盘映像的只读挂载点")
        verify_codesign(mount / app.name, trial)
        ensure(os.readlink(mount / "Applications") == "/Applications", "安装目录指向异常")
        ensure((mount / ".background.png").read_bytes() == art.read_bytes(), "安装背景不一致")
        with DSStore.open(str(mount / ".DS_Store"), "r") as db:
            frame = tuple(int(x) for x in re.findall(r"\d+", db["."]["bwsp"]["WindowBounds"]))
            ensure(frame == bounds[0] + bounds[1], "安装窗口位置不一致")
            icons = db["."]["icvp"]
            ensure(icons["backgroundType"] == 2 and icons["iconSize"] == cfg["iconSize"],
                   "安装背景或图标尺寸异常")
            for key, pos in locations.items():
                ensure(db[key]["Iloc"] == pos, "安装图标位置不一致")
    finally:
        if mount.is_mount():
            run("/usr/bin/hdiutil", "detach", mount)
        if mount.exists():
            mount.rmdir()
    print("通过 磁盘映像签名读回、背景、窗口与两个图标坐标", flush=True)


def artifact(app: Path, trial: bool, notes: str):
    output = app.parent
    package = output / (NAME + ".app.tar.gz")
    with tarfile.open(package, "w:gz", format=tarfile.USTAR_FORMAT) as tar:
        tar.add(app, arcname="Voidnix.app")
    if trial:
        key, public = test_keys()
        password = ""
    else:
        key = base64.b64decode(os.environ["VOIDNIX_SIGNING_KEY"].strip(), validate=True)
        public = (ROOT / "assets/update.pub").read_text()
        password = os.environ.get("VOIDNIX_SIGNING_PASSWORD", "")
    signature = sign_archive(package, key, password)
    url = f"https://github.com/litiantaos/Voidnix/releases/download/v{VERSION}/{package.name}"
    entry = dict(url=url, signature=signature)
    manifest = output / "native.json"
    manifest.write_text(json.dumps(dict(version=VERSION, notes=notes, platforms={TARGET: entry}),
                                   ensure_ascii=False, indent=2) + "\n", encoding="utf8")

    class Local(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            source = {"/archive": package, "/native.json": manifest}.get(self.path)
            if not source:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(source.stat().st_size))
            self.end_headers()
            with source.open("rb") as file:
                shutil.copyfileobj(file, self.wfile)

    with http.server.HTTPServer(("127.0.0.1", 0), Local) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            log = run(VERIFY, "test-package", output, env=dict(
                ENV, VOIDNIX_TEST_UPDATE_PUB=public, VOIDNIX_REPLAY_PORT=str(server.server_port),
                MallocSpaceEfficient="1", NSUnbufferedIO="YES"), timeout=150)
            ensure("全部应用文件读回一致".encode() in log, "未完成全包验证")
            print(log.decode().strip(), flush=True)
        finally:
            server.shutdown()
            thread.join()


def exchange(current: Path, staged: Path):
    # macOS renamex_np(RENAME_SWAP) 在同一卷内原子交换两个应用包。
    swap = ctypes.CDLL(None, use_errno=True).renamex_np
    if swap(os.fsencode(current), os.fsencode(staged), 0x2) != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def install(app: Path) -> None:
    target = Path("/Applications/Voidnix.app")
    ensure(not target.is_symlink(), "安装目标不能是符号链接")
    ensure(not (Path.home() / "Library/Application Support" / CONFIG["identifier"]).is_symlink(),
           "数据根目录不能是符号链接")
    with tempfile.TemporaryDirectory(dir=target.parent, prefix=".Voidnix-") as scratch:
        staged = Path(scratch) / target.name
        run("/usr/bin/ditto", "--norsrc", "--noextattr", app, staged)
        verify_codesign(staged, False)
        run(VERIFY, "test-idle")
        if target.exists():
            verify_codesign(target, False)
            ensure(plistlib.loads((target / "Contents/Info.plist").read_bytes())["CFBundleIdentifier"]
                   == CONFIG["identifier"], "安装目标标识异常")
            exchange(target, staged)
            try:
                verify_codesign(target, False)
            except Exception:
                exchange(target, staged)
                raise
        else:
            staged.rename(target)
    print("已安装", target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("trial", "release"))
    parser.add_argument("--notes", type=Path, help="UTF-8 发布说明文件")
    parser.add_argument("--notary-profile", help="仅正式包使用。显式提供已有钥匙串公证配置后才提交")
    parser.add_argument("--install", action="store_true", help="签名和归档校验通过后安装到本机")
    args = parser.parse_args()
    ensure(not args.install or args.mode == "release", "演练包不能安装")
    trial = args.mode == "trial"
    ensure(not trial or not args.notary_profile, "演练不得提交公证")
    if not trial:
        ensure(os.environ.get("APPLE_SIGNING_IDENTITY") not in (None, "", "-"), "缺少 Apple 签名身份")
        ensure(os.environ.get("VOIDNIX_SIGNING_KEY"),
               "缺少更新签名材料")
    ensure(re.fullmatch(r"\d+\.\d+\.\d+", VERSION), "版本号无效")
    ensure(VERIFY.is_file() and SOURCE.is_dir(), "请先构建 candidate 与 verify")
    ensure(CONFIG["identifier"] == IDS["release"], "发布配置与构建标识不匹配")
    verify_info = plistlib.loads((VERIFY.parent.parent / "Info.plist").read_bytes())
    ensure(verify_info["CFBundleIdentifier"] == IDS["verify"], "回放必须使用验证应用")
    notes = args.notes.read_text(encoding="utf8") if args.notes else ""
    ensure(len(notes.encode()) < 512 * 1024, "发布说明过长")
    packages = OUT / "packages"
    packages.mkdir(mode=0o700, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=packages, prefix=".preparing-") as folder:
        work = Path(folder)
        output = work / "artifacts"
        output.mkdir()
        app = output / "Voidnix.app"
        run("/usr/bin/ditto", "--norsrc", "--noextattr", SOURCE, app)
        for name in sorted(PARTS):
            binary = (app / "Contents/MacOS" / name).read_bytes()
            for root in (ROOT, Path.home()):
                ensure(os.fsencode(root) + b"/" not in binary, f"{name} 含本机构建路径")
        sign(app, trial, args.notary_profile)
        print("通过 应用与五个可执行文件校验", flush=True)
        artifact(app, trial, notes)
        image(app, output / (NAME + ".dmg"), trial)
        sums = []
        for file in sorted(path for path in output.iterdir() if path.is_file()):
            digest = hashlib.sha256()
            with file.open("rb") as stream:
                while chunk := stream.read(1048576):
                    digest.update(chunk)
            sums.append(f"{digest.hexdigest()}  {file.name}\n")
        (output / "SHA256SUMS").write_text("".join(sums))
        destination = Path(tempfile.mkdtemp(dir=packages, prefix=f"{args.mode}-{VERSION}-"))
        os.replace(output, destination)
        print(f"产物已就绪 {destination}")
        if args.install:
            install(destination / "Voidnix.app")
        if trial:
            print("演练包使用专用标识、临时签名和一次性公钥，无法启动正式宿主，禁止发布。")
        elif not args.notary_profile:
            print("未公证。系统授权按手动添加流程处理。")


if __name__ == "__main__":
    main()
