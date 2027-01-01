"""Checks pausing, resuming, the queue and the list of downloads.

    python tests\\downloads.py [--exe PATH] [--only TEXT]

Operation is that of suspension.py, so the mouse and the keyboard stay free.
Needs psutil. The server is on a loopback address, sends slowly, and can break
its connections. Files go to target\\bench\\files.
"""

import argparse
import collections
import os
import random
import threading
import time
from pathlib import Path

import suspension
from benchmark import EXE, WM_CLOSE, Server, user32
from recovery import notice
from security import FILES, SITE, TEMP, begin, waits
from suspension import check, stop

PORT = 18591
SIZE = 3_000_000
DATA = random.Random(5).randbytes(SIZE)
CHUNK = 20_000


class Source:
    """What the server was asked for, and how it behaves."""

    def __init__(self):
        self.clear()

    def clear(self):
        self.starts = collections.defaultdict(list)  # Where each request began.
        self.cut, self.down, self.refuse = set(), set(), set()
        self.delay = 0.1


SOURCE = Source()


class Handler(suspension.Handler):
    # Chromium continues nothing that came over HTTP/1.0.
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        path, _, name = self.path.partition("?")
        if path == "/get":
            script = f"<script>setTimeout(() => location.href = '/file?{name}', 300)</script>"
            return self.reply(f"<title>Get</title>{script}".encode())
        if path != "/file":
            return self.reply(b"")
        asked = self.headers.get("Range")
        start = int(asked.removeprefix("bytes=").split("-")[0]) if asked else 0
        SOURCE.starts[name].append(start)
        self.close_connection = True
        if start and name in SOURCE.down:
            return None
        if start and name in SOURCE.refuse:
            return self.send_error(404)
        self.send_response(206 if start else 200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Disposition", f"attachment; filename={name}")
        self.send_header("Content-Length", str(SIZE - start))
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("ETag", '"one"')
        if start:
            self.send_header("Content-Range", f"bytes {start}-{SIZE - 1}/{SIZE}")
        self.end_headers()
        try:
            for at in range(start, SIZE, CHUNK):
                if name in SOURCE.cut and at > SIZE // 3:
                    SOURCE.cut.discard(name)
                    return
                self.wfile.write(DATA[at:at + CHUNK])
                time.sleep(SOURCE.delay)
        except OSError:
            pass


class Case:
    def __init__(self, exe, names):
        SOURCE.clear()
        # Chromium allows a page one download without a click, so each has its tab.
        self.browser, self.hands = begin(exe, [f"http://{SITE}:{PORT}/get?{n}" for n in names])

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.browser.process.poll() is None:
            stop(self.browser, self.hands)
        else:
            self.hands.close()

    def next(self):
        self.hands.use("press", "^Tab " + SITE.replace(".", "\\.") + "$")

    def list(self):
        self.hands.use("press", "^Menu")
        self.hands.use("press", "^Downloads")

    def row(self, name):
        """The text of the download, without its buttons."""
        found = self.hands.ask("names", f"^{name}  ").split("|")
        return found[0]

    def shows(self, name, text, seconds=15):
        right = waits(lambda: text in self.row(name), seconds)
        if not right:
            print(f"      {name}: {self.row(name)!r}")
        return right

    def press(self, text, name):
        self.hands.use("press", f"^{text}: {name} ")


def whole(name):
    file = FILES / name
    return waits(lambda: file.exists() and file.stat().st_size == SIZE, 30) and file.read_bytes() == DATA


def left_over():
    return sorted(p.name for p in FILES.iterdir())


def pausing(exe):
    with Case(exe, ["a.mp4", "b.zip"]) as case:
        case.list()
        yield "progress has the size and the time left", case.shows("a.mp4", "s left")
        case.press("Pause", "a.mp4")
        yield "it pauses", case.shows("a.mp4", "paused at")
        time.sleep(1)
        before = case.row("a.mp4")
        time.sleep(3)
        yield "and nothing arrives", before == case.row("a.mp4")
        case.press("Resume", "a.mp4")
        yield "it resumes", case.shows("a.mp4", "/s")
        SOURCE.delay = 0
        yield "the file is right", whole("a.mp4")
        yield "from one request", SOURCE.starts["a.mp4"] == [0]
        SOURCE.delay = 0.1
        case.next()
        yield "another starts", case.shows("b.zip", "/s")
        case.press("Pause", "b.zip")
        case.shows("b.zip", "paused at")
        case.press("Cancel this download", "b.zip")
        yield "a paused one can be cancelled", case.shows("b.zip", "cancelled")
        yield "and leaves no part", waits(lambda: left_over() == ["a.mp4"])


def broken(exe):
    names = ["a.mp4", "b.zip", "c.pdf", "d.mp3"]
    with Case(exe, names) as case:
        SOURCE.cut, SOURCE.down = {*names}, {*names[1:]}
        case.list()
        yield "a file arrives over a broken connection", whole("a.mp4")
        starts = SOURCE.starts["a.mp4"]
        yield f"and goes on where it stopped {starts}", len(starts) == 2 and starts[1] > 0
        case.next()
        yield "a lost connection is told", notice(case.hands, "You can resume it", 40) is not None
        yield "the list keeps its part", case.shows("b.zip", "stopped at")
        tries = len(SOURCE.starts["b.zip"])
        SOURCE.down.discard("b.zip")
        case.press("Resume", "b.zip")
        yield "it goes on to the end", whole("b.zip")
        later = SOURCE.starts["b.zip"][tries:]
        yield f"from where it stopped {later}", len(later) == 1 and later[0] > 0
        case.next()
        yield "another breaks", case.shows("c.pdf", "stopped at", 40)
        case.press("Cancel this download", "c.pdf")
        arrived = ["a.mp4", "b.zip"]
        yield "its part is deleted", waits(lambda: left_over() == arrived) or print(left_over())
        case.next()
        case.shows("d.mp3", "stopped at", 40)
        SOURCE.down.clear()
        SOURCE.refuse.add("d.mp3")
        case.press("Resume", "d.mp3")
        yield "a file that is gone fails", case.shows("d.mp3", "failed", 20)
        yield "without a part", waits(lambda: left_over() == arrived)


def queue(exe):
    names = ["a.mp4", "b.zip", "c.pdf", "d.mp3", "e.txt"]
    with Case(exe, names) as case:
        SOURCE.delay = 0.6
        case.list()
        for name in names:
            if name != "a.mp4":
                case.next()
            waits(lambda: case.row(name) != "")
        yield "three run", all(case.shows(n, "/s") for n in names[:3])
        yield "the others wait", all(case.shows(n, "waiting") for n in names[3:])
        case.press("Start now", "e.txt")
        yield "one starts when asked", case.shows("e.txt", "/s")
        yield "the one before it still waits", "waiting" in case.row("d.mp3")
        case.hands.use("press", "^Downloads: Pause all$")
        yield "all pause", all(case.shows(n, "paused at") for n in names)
        case.hands.use("press", "^Downloads: Resume all$")
        yield "three run again", waits(lambda: sum("/s" in case.row(n) for n in names) == 3)
        yield "two wait", sum("waiting" in case.row(n) for n in names) == 2
        case.hands.use("press", "^Show these downloads: All types$")
        case.hands.use("press", "^Archives$")
        yield "one type is shown", waits(lambda: case.row("b.zip") and not case.row("a.mp4"))
        case.hands.use("press", "^Show these downloads: Archives$")
        case.hands.use("press", "^All types$")
        yield "then all", waits(lambda: all(case.row(n) for n in names))
        SOURCE.delay = 0
        yield "all arrive", all(whole(n) for n in names)


def closing(exe):
    with Case(exe, ["a.mp4"]) as case:
        case.list()
        case.shows("a.mp4", "/s")
        case.press("Pause", "a.mp4")
        case.shows("a.mp4", "paused at")
        user32.PostMessageW(case.browser.hwnd, WM_CLOSE, 0, 0)
        time.sleep(2)
        yield "closing asks about a paused one", case.browser.process.poll() is None
        case.hands.use("press", "^(Cancel|Close|Quit).*not finished")
        yield "and can close all the same", waits(lambda: case.browser.process.poll() is not None, 20)
        yield "no part stays", waits(lambda: left_over() == [])


GROUPS = {"pausing": pausing, "broken": broken, "queue": queue, "closing": closing}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    parser.add_argument("--only", choices=GROUPS)
    args = parser.parse_args()
    exe = Path(args.exe).resolve()
    TEMP.mkdir(parents=True, exist_ok=True)
    os.environ["TMP"] = os.environ["TEMP"] = str(TEMP)
    server = Server((SITE, PORT), Handler)
    server.handle_error = lambda *_: None  # The browser left.
    threading.Thread(target=server.serve_forever, daemon=True).start()
    right = []
    for group, test in GROUPS.items():
        if args.only not in (None, group):
            continue
        print(f"--- {group}")
        right += [check(what, bool(result)) for what, result in test(exe)]
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
