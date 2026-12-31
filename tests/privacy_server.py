"""Serves fixtures/privacy.html and keeps what pages report.

    python tests/privacy_server.py OUTPUT.jsonl [PORT]

Open http://127.0.0.1:PORT/?label=NAME in the browser, and the same page on
http://localhost:PORT/ for another site. The STUN server on the next port tells
WebRTC the address it was asked from, as one on the internet would. Add
&stun=ADDRESS:PORT to ask it on another address of this computer. /frame shows
the page of the other site in a frame that may ask for everything. A debug build
with KNOWHERE_TEST_PERMISSIONS set treats port 18562 as the internet and
has a camera and a microphone that are not real.
"""

import http.server
import json
import pathlib
import socket
import struct
import sys
import threading

OUTPUT = pathlib.Path(sys.argv[1])
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 18560
PAGE = pathlib.Path(__file__).with_name("fixtures") / "privacy.html"
LOCK = threading.Lock()
SEEN = ("Accept-Language", "User-Agent", "Sec-CH-UA", "Sec-CH-UA-Platform", "DNT", "Sec-GPC")


def keep(kind, value):
    with LOCK, OUTPUT.open("a", encoding="utf-8") as f:
        f.write(json.dumps({"kind": kind, "value": value}) + "\n")


class Handler(http.server.BaseHTTPRequestHandler):
    def answer(self, body, kind):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path, html = self.path.split("?")[0], "text/html; charset=utf-8"
        if path == "/":
            self.answer(PAGE.read_bytes(), html)
        elif path == "/near":
            self.answer(b"near", "text/plain")
        elif path == "/frame":
            other = "127.0.0.1" if self.headers["Host"].startswith("localhost") else "localhost"
            allow = "geolocation *; camera *; microphone *; clipboard-read *"
            page = (f'<!doctype html><title>Frame</title><iframe width=900 height=500 allow="{allow}" '
                    f'src="http://{other}:{PORT}/?quiet"></iframe>')
            self.answer(page.encode(), html)
        else:
            self.send_error(404)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        headers = {name: self.headers.get(name) for name in SEEN}
        if self.path == "/report":
            keep("report", {**json.loads(body), "headers": headers})
        else:
            keep("answer", body)
        self.answer(json.dumps(headers).encode(), "application/json")

    def log_message(self, *_):
        pass


def stun():
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind(("0.0.0.0", PORT + 1))
    while True:
        try:
            data, (host, port) = server.recvfrom(2048)
        except ConnectionResetError:
            continue
        if len(data) < 20 or data[:2] != b"\x00\x01":
            continue
        keep("stun", host)
        cookie = 0x2112A442
        address = struct.unpack("!I", socket.inet_aton(host))[0] ^ cookie
        value = struct.pack("!BBHI", 0, 1, port ^ (cookie >> 16), address)
        attribute = struct.pack("!HH", 0x0020, len(value)) + value
        server.sendto(struct.pack("!HH", 0x0101, len(attribute)) + data[4:20] + attribute, (host, port))


if __name__ == "__main__":
    threading.Thread(target=stun, daemon=True).start()
    internet = http.server.ThreadingHTTPServer(("127.0.0.1", PORT + 2), Handler)
    threading.Thread(target=internet.serve_forever, daemon=True).start()
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
