"""应用标识核对与 Minisign 签名。私钥和口令不进入命令行、更新清单或应用包。"""
import base64
import json
import os
import subprocess
import tempfile
from pathlib import Path


def bundle_ids():
    # 签名边界独立核对生成值，避免错误配置将演练、验证或候选包当作正式包。
    ids = json.loads((Path(__file__).resolve().parent.parent / ".native/identifiers.json").read_bytes())
    release = "com.litiantao.voidnix"
    preview = release + ".native"
    if ids != dict(release=release, preview=preview, candidate=preview + ".candidate",
                   verify=preview + ".verify", trial=preview + ".update-trial"):
        raise ValueError("构建标识与签名预期不一致")
    return ids


def minisign(*args, password="", **kwargs):
    env = {k: os.environ[k] for k in ("PATH", "HOME", "TMPDIR") if k in os.environ}
    subprocess.run(["minisign", *args], check=True, env=env, input=(password + "\n").encode(),
                   start_new_session=True, capture_output=True, timeout=60, **kwargs)


def test_keys():
    with tempfile.TemporaryDirectory() as folder:
        secret, public = Path(folder) / "test.key", Path(folder) / "test.pub"
        minisign("-G", "-E", "-W", "-s", secret, "-p", public)
        return secret.read_bytes(), public.read_text()


def sign_archive(archive, key, password=""):
    signature = Path(str(archive) + ".sig")
    with tempfile.TemporaryFile() as secret:
        secret.write(key)
        secret.seek(0)
        fd = secret.fileno()
        minisign("-S", "-s", f"/dev/fd/{fd}", "-m", archive, "-x", signature,
                 pass_fds=(fd,), password=password)
    return base64.b64encode(signature.read_bytes()).decode()
