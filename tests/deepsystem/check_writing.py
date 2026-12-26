"""Drive actual CLI requests against an isolated loopback provider."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


class Provider(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["stream"] is True and body["model"] == "writer"
        assert "reasoning_effort" not in body and "chat_template_kwargs" not in body
        instruction, text = body["messages"]
        assert "Rewrite" in instruction["content"] and text["content"] == "/open notes"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for part in ["<thi", "nk>ignore this</think>", "OPEN:", "notes"]:
            data = json.dumps({"choices": [{"delta": {"content": part}}]})
            self.wfile.write(f"data: {data}\n\n".encode())
        if self.server.finish:
            self.wfile.write(b"data: [DONE]\n\n")


with tempfile.TemporaryDirectory() as home, HTTPServer(("127.0.0.1", 0), Provider) as provider:
    config = Path(home) / "FinnOS/DeepSystem.conf"
    config.parent.mkdir()
    config.write_text(f"[General]\nendpoint=http://127.0.0.1:{provider.server_port}/v1\nmodel=mini,writer\n")
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    try:
        for provider.finish in (True, False):
            result = subprocess.run([sys.argv[1], "--quick", "--action", "rewrite"],
                                    env=dict(os.environ, XDG_CONFIG_HOME=home),
                                    input="/open notes", text=True, capture_output=True, timeout=10)
            if provider.finish:
                assert result.returncode == 0 and result.stdout == "OPEN:notes", result
            else:
                assert result.returncode and not result.stdout and "interrupted" in result.stderr, result
    finally:
        provider.shutdown()
