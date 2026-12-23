#!/usr/bin/env python3
"""在回环地址模拟 Chat Completions SSE，驱动独立验证包。不会请求外网或读取真实凭据。"""
import json
import os
import subprocess
import sys
import socket
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

observed = []


class Chat(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        messages = request['messages']
        last = messages[-1]
        user = next(m['content'] for m in reversed(messages) if m['role'] == 'user')
        assert self.path == '/v1/chat/completions'
        assert self.headers.get('Authorization') == 'Bearer local-test'
        if user == '路由':
            observed.append((user, 'route'))
            body = b'{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}'
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        assert user in ('同意', '拒绝', '中断')
        assert messages[0]['role'] == 'system' and '包括只读命令' in messages[0]['content']
        if last['role'] == 'tool':
            result = last['content'].strip()
            assert (user == '同意' and result == 'native-proof') or (user == '拒绝' and '拒绝' in result)
            observed.append((user, 'result'))
            frames = [{'content': s} for s in ['**已', '完成**\n\n', '回读正常']]
            reason = 'stop'
        else:
            observed.append((user, 'invoke'))
            args = json.dumps({'cmd': 'echo', 'args': ['native-proof']})
            call = {'index': 0, 'id': 'run-1', 'type': 'function',
                    'function': {'name': 'run_command', 'arguments': args}}
            frames = [{'reasoning_content': '收到测试'}, *[{'content': '中'} for _ in range(96)],
                      {'tool_calls': [call]}]
            reason = 'tool_calls'
        chunks = [dict(delta=d) for d in frames]
        chunks.append(dict(delta={}, finish_reason=reason))
        body = (''.join('data: ' + json.dumps({'choices': [item]}, ensure_ascii=False)
                        + '\r\n\r\n' for item in chunks) + 'data: [DONE]\n\n').encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def run():
    rounds = max(1, min(20, int(os.environ.get('VOIDNIX_AI_ROUNDS', '1'))))
    with ThreadingHTTPServer(('127.0.0.1', 0), Chat) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            with socket.socket() as reservation:
                reservation.bind(('127.0.0.1', 0))
                port = reservation.getsockname()[1]
            env = dict(os.environ, VOIDNIX_TEST_GATEWAY_PORT=str(port), MallocSpaceEfficient='1', VOIDNIX_AGENT_PORT=str(server.server_port))
            subprocess.run([sys.argv[1], 'test-agent', sys.argv[2]], env=env, timeout=45 + rounds * 3, check=True)
        finally:
            server.shutdown()
            worker.join()
    assert observed == [('路由', 'route')] + [('同意', 'invoke'), ('同意', 'result'), ('拒绝', 'invoke'),
                        ('拒绝', 'result'), ('中断', 'invoke')] * rounds + [('中断', 'invoke')], observed
    print(f'已核对全部 {2 + rounds * 5} 次回环请求。每轮仅允许时执行一次，拒绝、中止和退出均无执行结果回传。')


if __name__ == '__main__':
    run()
