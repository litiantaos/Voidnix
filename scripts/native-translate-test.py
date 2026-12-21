"""隔离回放有道表单和 Chat Completions 流，测试包只发送固定样本至本机。"""

import json
import os
import subprocess
import sys
import threading
import time
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs

observed = []


class Translation(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/youdao":
            data = parse_qs(raw.decode())
            assert data["appKey"] == ["example"] and data["signType"] == ["v3"]
            assert data["from"] == ["auto"] and data["to"] in (["zh-CHS"], ["zh"], ["en"])
            engine, text = "youdao", data["q"][0]
            response = ({"errorCode": "202"} if text == "error" else
                        {"errorCode": "0", "translation": ["有道 · " + text]})
            kind = "application/json"
            body = json.dumps(response).encode()
        else:
            assert self.path == "/v1/chat/completions"
            assert self.headers["Authorization"] == "Bearer local-test"
            data = json.loads(raw)
            engine = data["model"]
            assert data["stream"] and engine in ("test", "test-2")
            content = data["messages"][-1]["content"]
            assert content.startswith("SAMPLE ")
            text = content[len("SAMPLE "):]
            kind = "text/event-stream"
            deltas = [{"delta": {"content": x}} for x in ("「翻译：", engine, " · ", text, "」")]
            deltas.append({"delta": {}, "finish_reason": "stop"})
            body = ("".join("data: " + json.dumps({"choices": [item]}, ensure_ascii=False)
                            + "\n\n" for item in deltas) + "data: [DONE]\n\n").encode()
        observed.append((engine, text))
        if text == "old":
            time.sleep(0.24)
        if engine == "test":
            time.sleep(0.015)
        try:
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass


def run():
    with ThreadingHTTPServer(("127.0.0.1", 0), Translation) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            env = dict(os.environ, MallocSpaceEfficient="1", VOIDNIX_REPLAY_PORT=str(server.server_port))
            subprocess.run([sys.argv[1], "test-translate", sys.argv[2]], env=env, timeout=90, check=True)
        finally:
            server.shutdown()
            worker.join()
    buckets = Counter(observed)
    for text in ("hello", "fresh", "error"):
        for engine in ("youdao", "test", "test-2"):
            assert buckets[engine, text] == 1, (engine, text)
    print(f"本机回放 {len(observed)} 次请求，三个来源的文本、模型和服务端点已核对。")


if __name__ == "__main__":
    run()
