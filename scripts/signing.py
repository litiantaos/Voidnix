"""Minisign 签名。私钥和口令不进入命令行、更新清单或应用包。"""
import base64
import os
import subprocess
import tempfile
from pathlib import Path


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
