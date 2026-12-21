"""只在回环接口收发验证包合成的 PNG，检查提交、下载与失败重试。"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import base64
import json
import os
import subprocess
import sys
import threading
import time


class Bria(BaseHTTPRequestHandler):
    inputs = []
    downloads = 0

    def log_message(self, *_):
        pass

    def send(self, data, status=200):
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        assert self.path == "/bria"
        assert self.headers["api_token"] == "fixture"
        assert self.headers["Content-Type"] == "application/json"
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert request["sync"] is True and request["preserve_alpha"] is True
        image = base64.b64decode(request["image"], validate=True)
        assert image.startswith(b"\x89PNG\r\n\x1a\n")
        Bria.inputs.append(image)
        time.sleep(0.08)
        if len(Bria.inputs) == 2:
            self.send(b'{"error":{"message":"retry"}}', 429)
        else:
            self.send(b'{"result":{"image_url":"https://cdn.example.com/result.png"}}')

    def do_GET(self):
        assert self.path == "/result.png" and "api_token" not in self.headers
        Bria.downloads += 1
        self.send(Bria.inputs[-1])


def run():
    with ThreadingHTTPServer(("127.0.0.1", 0), Bria) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            env = dict(os.environ, MallocSpaceEfficient="1", VOIDNIX_REPLAY_PORT=str(server.server_port))
            timeout = 180 + 4 * int(env.get("VOIDNIX_IMAGE_ROUNDS", "2"))
            result = subprocess.run([sys.argv[1], "test-image", sys.argv[2]], env=env, timeout=timeout)
            if result.returncode:
                raise SystemExit(result.returncode)
        finally:
            server.shutdown()
            worker.join()
    assert len(Bria.inputs) == 4 and Bria.downloads == 3
    assert Bria.inputs[0] != Bria.inputs[1] == Bria.inputs[2]
    print("本地图片请求 4 次，结果下载 3 次，失败后只重试了第 2 张。")


if __name__ == "__main__":
    run()
