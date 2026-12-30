"""为卡通手烘帧脚本提供本机文件服务，渲染结果写到调用者指定的临时目录。"""
import base64, http.server, os, sys, tempfile, urllib.parse

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8795
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(tempfile.gettempdir(), "hand-toon-fit")
os.makedirs(OUT, exist_ok=True)


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=ROOT, **k)

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, *a):
        pass

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        if u.path.startswith("/__shots/"):
            p = os.path.join(OUT, os.path.basename(urllib.parse.unquote(u.path)))
            if not os.path.exists(p):
                self.send_error(404)
                return
            data = open(p, "rb").read()
            self.send_response(200)
            self.send_header("Content-Type", "application/json" if p.endswith(".json") else "application/octet-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        return super().do_GET()

    def do_POST(self):
        u = urllib.parse.urlparse(self.path)
        if u.path != "/__save":
            self.send_error(404)
            return
        name = os.path.basename(urllib.parse.parse_qs(u.query).get("name", ["shot.png"])[0])
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if body.startswith(b"data:"):
            body = base64.b64decode(body.split(b",", 1)[1])
        with open(os.path.join(OUT, name), "wb") as f:
            f.write(body)
        self.send_response(200)
        self.end_headers()
        self.wfile.write(os.path.join(OUT, name).encode())


if __name__ == "__main__":
    print(f"docs/hand → http://127.0.0.1:{PORT}/tools/toon-bake/bake.html  输出：{OUT}")
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
