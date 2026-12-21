#!/usr/bin/env python3
"""用一次性签名材料、回环 HTTP 和独立数据的完整验证程序测试更新链路。"""

import http.server
import json
import os
import pathlib
import platform
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time

from signing import sign_archive, test_keys

Path = pathlib.Path
ID = "com.litiantao.voidnix.native.update-trial"
ARCH = "aarch64" if platform.machine() == "arm64" else platform.machine()
KEY = f"darwin-{ARCH}-native"
RELEASE = "34.0.0"
URL = f"https://github.com/litiantaos/Voidnix/releases/download/v{RELEASE}/Voidnix-{RELEASE}-{KEY}.app.tar.gz"


def tool(folder, *args):
    env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "LANG", "TMPDIR", "USER")}
    run = subprocess.run(args, cwd=folder, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                         timeout=60, stdin=subprocess.DEVNULL)
    if run.returncode:
        raise RuntimeError(f"{Path(args[0]).name} 未通过，退出状态 {run.returncode}")


def application(root, version, helper, runner, identity=ID):
    app = root / "Voidnix.app"
    directory = app / "Contents/MacOS"
    directory.mkdir(parents=True)
    shutil.copy2(helper, directory / "Updater")
    shutil.copy2(runner, directory / "NativeLauncher")
    info = dict(CFBundleIdentifier=identity, CFBundleName="Voidnix Upgrade Trial", CFBundleExecutable="NativeLauncher",
                CFBundlePackageType="APPL", CFBundleVersion="1", CFBundleShortVersionString=version, LSUIElement=True)
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    tool(root, "/usr/bin/codesign", "--force", "--sign", "-", app)
    tool(root, "/usr/bin/codesign", "--verify", "--strict", "--deep", app)
    return app


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path not in self.server.data:
            self.send_error(404)
            return
        payload = self.server.data[self.path]
        if payload is None:
            self.send_error(503)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        for i in range(0, len(payload), 8192):
            try:
                self.wfile.write(payload[i:i+8192])
            except (ConnectionError, BrokenPipeError):
                break


def test(folder, server, verify, output, case, key, public):
    case_dir = folder / case
    case_dir.mkdir()
    (case_dir / "incoming").mkdir()
    helper = verify.with_name("Updater")
    current = application(case_dir, "0.0.1", helper, verify)
    version = "33.9.0" if case == "version" else RELEASE
    runner = folder / f"{case}.bin" if case in ("crash", "pending") else verify
    incoming = application(case_dir / "incoming", version, helper, runner,
                           ID + ".other" if case == "identifier" else ID)
    if case == "damaged":
        (incoming / "Contents/MacOS/NativeLauncher").write_bytes(b"modified")
    package = case_dir / "update.app.tar.gz"
    with tarfile.open(package, "w:gz", format=tarfile.USTAR_FORMAT) as tar:
        tar.add(incoming, arcname="Voidnix.app")
        if case == "link":
            link = tarfile.TarInfo("Voidnix.app/Contents/Resources/alias")
            link.type = tarfile.SYMTYPE
            link.linkname = "other"
            tar.addfile(link)
    sig = sign_archive(package, key)
    url = URL.replace("github.com/", "example.invalid/") if case == "origin" else URL
    declared = "101.12345.12345" if case.startswith("long") else RELEASE
    url = url.replace(RELEASE, declared)
    info = dict(version=declared, notes="修复已知问题\nImprove launcher performance.",
                platforms={KEY: dict(url=url, signature=sig)})
    manifest = json.dumps(info, ensure_ascii=False).encode()
    body = package.read_bytes()
    if case == "tampered":
        body = body[:-1] + bytes([body[-1] ^ 1])
    server.data = {"/native.json": (None if case == "offline" else
                                    (b"x" * 1048577 if case == "oversized" else manifest)),
                   "/archive": body}
    env = {k: v for k, v in os.environ.items() if not k.startswith(("APPLE_", "VOIDNIX_"))}
    env.update(VOIDNIX_TEST_UPDATE_PUB=public,
               VOIDNIX_REPLAY_PORT=str(server.server_port), VOIDNIX_UPDATE_CASE=case, VOIDNIX_TRIAL_APP=str(current),
               MallocSpaceEfficient="1", NSUnbufferedIO="YES")
    if case not in {"normal", "tampered", "offline", "long-en", "long-zh"}:
        env["VOIDNIX_METRICS"] = "1"
    print("演练", case, flush=True)
    proc = subprocess.run([verify, "test-update", output], env=env, capture_output=True, timeout=45, text=True)
    print(proc.stdout.strip(), flush=True)
    if proc.stderr:
        print(proc.stderr.strip()[-700:], flush=True)
    if proc.returncode:
        raise RuntimeError(case + " 验证程序失败")
    launched = case in ("normal", "crash", "replace")
    marker = case_dir / "started"
    pending = case == "pending"
    if launched or pending:
        signal = case_dir / "alive" if pending else marker
        end = time.monotonic() + 12
        while not signal.is_file() and time.monotonic() < end:
            time.sleep(0.02)
        if not signal.is_file():
            raise RuntimeError("更新后未重新启动")
    assert launched == marker.is_file()
    restored = plistlib.loads((current / "Contents/Info.plist").read_bytes())
    expected = RELEASE if case == "normal" or pending else "0.0.1"
    assert restored["CFBundleShortVersionString"] == expected
    if launched:
        assert marker.read_text() == expected
        assert (case_dir / "state/.native-data").read_bytes() == b"1\n"
        print("通过 重启后装配 26 个扩展、首个计算结果与启动握手", flush=True)
    staged = list(case_dir.glob(".Voidnix-*/Voidnix.app"))
    if case == "normal":
        assert not staged
    if pending:
        assert len(staged) == 1
        backup = plistlib.loads((staged[0] / "Contents/Info.plist").read_bytes())
        assert backup["CFBundleShortVersionString"] == "0.0.1"
        tool(folder, "/usr/bin/codesign", "--verify", "--strict", "--deep", staged[0])
        print("通过 新进程未确认且仍存活时保留两版，未另起写者", flush=True)
    tool(folder, "/usr/bin/codesign", "--verify", "--strict", "--deep", current)
    print(f"通过 更新 {case} 后的版本、签名与启动结果一致", flush=True)


def main():
    os.umask(0o077)
    verify = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    cases = sys.argv[3:] or ["normal", "crash", "pending", "replace", "tampered", "late", "version",
                            "identifier", "damaged", "link", "origin", "oversized", "offline", "long-zh", "long-en"]
    with tempfile.TemporaryDirectory(prefix="native-update-trial-") as path:
        temp = Path(path)
        key, public = test_keys()
        # 只有两种启动故障替换新程序。正常启动和回退都运行完整的隔离宿主。
        for name, code in {
            "crash": "exit(9)",
            "pending": """
close(STDOUT_FILENO)
usleep(700_000)
let dir = Bundle.main.bundleURL.deletingLastPathComponent()
try Data().write(to: dir.appendingPathComponent("alive"))
""",
        }.items():
            if name in cases:
                script = temp / "main.swift"
                script.write_text("import Foundation\n" + code)
                tool(temp, "/usr/bin/xcrun", "swiftc", "-Osize", script, "-o", temp / f"{name}.bin")
        with http.server.HTTPServer(("127.0.0.1", 0), Handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                for case in cases:
                    test(temp, server, verify, output, case, key, public)
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    main()
