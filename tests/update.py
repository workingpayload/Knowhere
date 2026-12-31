"""Checks updates in the window: offers, refusals and the start of an installer.

    python tests\\update.py [--exe PATH]

Works with a debug build, which takes the address and the key from the
environment. The key is new for each run. The installer is a small program that
writes down its arguments, so nothing is installed. Needs psutil and cargo.
"""

import argparse
import json
import os
import shutil
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path

import suspension
from benchmark import BENCH, ROOT, Browser, Server, seed
from recovery import notice
from suspension import EXE, HOSTS, WEB, Handler, Hands, check, select, start, stop

suspension.NAMES = NAMES = ["shown", "plain"]
PORT = 18573
FOLDER = BENCH / "updates"
KEY = BENCH / "update-test.key"
RECORDER = r"""
$code='class P{static void Main(string[] a){System.IO.File.WriteAllLines(
System.IO.Path.Combine(System.Environment.GetEnvironmentVariable("LOCALAPPDATA"),"installed.txt"),a);}}'
Add-Type -TypeDefinition $code -OutputAssembly $env:RECORDER -OutputType ConsoleApplication
"""
ASKED = []


class Updates(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        ASKED.append((self.path, self.headers.get("Cookie")))
        file = FOLDER / Path(self.path).name
        body = file.read_bytes() if file.is_file() else b"missing"
        self.send_response(200 if file.is_file() else 404)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def key(*arguments):
    command = ["cargo", "run", "-q", "--locked", "-p", "browser-update", "--example", "release_key", "--"]
    done = subprocess.run([*command, *map(str, arguments)], cwd=ROOT, check=True, capture_output=True, text=True)
    return done.stdout.strip()


def offer(version, days=30):
    installer = FOLDER / f"Knowhere-{version}-x64-setup.exe"
    if not installer.exists():
        shutil.copy(BENCH / "recorder.exe", installer)
    key("sign", KEY, version, installer, days, FOLDER / "update.txt")
    return installer


def settings(hands, text):
    """The row about the version, or nothing."""
    end = time.time() + 10
    while time.time() < end:
        row = hands.ask("names", "^Knowhere [0-9].*" + text)
        if row:
            return row
        time.sleep(0.5)
    print("settings:", hands.ask("names", "Knowhere [0-9]"))
    return ""


def ask_again(hands):
    hands.use("press", "Check now")


def steps(browser, hands, home, exe):
    data = home / "Knowhere"
    text = "Version 0.9.0 of the browser is available"
    offered = notice(hands, text, 8) is not None
    if not offered:
        # It is on the tab that was in front at that moment.
        select(hands, "plain")
        offered = notice(hands, text, 5) is not None
    yield "asked by itself", offered
    yield "only the announcement", [path for path, _ in ASKED] == ["/u/update.txt"]
    yield "without cookies", all(cookie is None for _, cookie in ASKED)
    hands.use("press", "^Continue\\.")
    yield "downloaded", notice(hands, "Version 0.9.0 is ready", 20) is not None
    hands.use("press", "^Menu$")
    hands.use("press", "^Settings")
    yield "settings show it", settings(hands, "version 0\\.9\\.0 is ready")
    saved = data / "Updates" / "Knowhere-0.9.0-x64-setup.exe"
    saved.write_bytes(b"MZ changed on the disk")
    hands.use("press", "^Restart now")
    code = browser.process.wait(60)
    hands.close()
    yield f"a changed installer is not started, exit code {code}", code == 7 and not (home / "installed.txt").exists()

    saved.unlink()
    browser = Browser(exe, home)
    hands = Hands(browser)
    try:
        time.sleep(8)
        yield "asked only once a day", len(ASKED) == 2
        hands.use("press", "^Menu$")
        hands.use("press", "^Settings")

        good = (FOLDER / "update.txt").read_bytes()
        (FOLDER / "update.txt").write_bytes(good.replace(b"0.9.0", b"0.9.1"))
        ask_again(hands)
        yield "changed announcement", notice(hands, "is not genuine", 10) is not None
        offer("0.8.0")
        ask_again(hands)
        yield "older than before", notice(hands, "offers an older version", 10) is not None
        (FOLDER / "update.txt").unlink()
        ask_again(hands)
        yield "server without announcement", notice(hands, "cannot be reached", 10) is not None

        installer = offer("0.9.2")
        installer.write_bytes(installer.read_bytes()[:-1] + b"x")
        ask_again(hands)
        yield "newer version", notice(hands, "Version 0.9.2 of the browser is available", 10) is not None
        hands.use("press", "^Continue\\.")
        yield "a damaged download is refused", notice(hands, "could not be downloaded", 20) is not None
        yield "and not kept", not list((data / "Updates").glob("*0.9.2*"))
        installer.unlink()
        offer("0.9.2")
        ask_again(hands)
        notice(hands, "Version 0.9.2 of the browser is available", 10)
        hands.use("press", "^Download: Knowhere")
        yield "downloaded", notice(hands, "Version 0.9.2 is ready", 20) is not None
        hands.use("press", "^Continue\\.")
        code = browser.process.wait(60)
        time.sleep(2)
        yield f"the browser ended with {code}", code == 0
        arguments = (home / "installed.txt").read_text().split()
        yield f"installer started with {arguments}", arguments == ["/SILENT", "/NORESTART", "/UPDATE=1"]
        yield "the tabs are kept", len(json.loads((data / "session.json").read_text())["tabs"]) >= 2
    finally:
        if browser.process.poll() is None:
            stop(browser, hands)
        else:
            hands.close()

    count = len(ASKED)
    (data / "Updates" / "state.json").unlink()
    file = data / "preferences.json"
    file.write_text(json.dumps(json.loads(file.read_text()) | {"check_updates": False}))
    browser = Browser(exe, home)
    hands = Hands(browser)
    try:
        time.sleep(10)
        yield "switched off: no request", len(ASKED) == count
        hands.use("press", "^Menu$")
        hands.use("press", "^Settings")
        offer("0.1.0")
        ask_again(hands)
        yield "nothing newer", settings(hands, "this is the newest version")
        offer("0.1.0", 0)
        time.sleep(2)
        ask_again(hands)
        yield "nothing newer, but expired", notice(hands, "information is out of date", 10) is not None
        offer("0.9.0", 0)
        time.sleep(2)
        ask_again(hands)
        yield "expired, but newer than this one", notice(hands, "Version 0.9.0 of the browser", 10) is not None
    finally:
        stop(browser, hands)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    exe = Path(parser.parse_args().exe).resolve()
    shutil.rmtree(FOLDER, ignore_errors=True)
    FOLDER.mkdir(parents=True)
    KEY.unlink(missing_ok=True)
    recorder = BENCH / "recorder.exe"
    recorder.unlink(missing_ok=True)
    subprocess.run(["powershell", "-NoProfile", "-Command", RECORDER], check=True,
                   env=os.environ | {"RECORDER": str(recorder)})
    # Starts the browser if there is no such profile yet. That must not ask for updates.
    seed(exe)
    os.environ["KNOWHERE_TEST_UPDATE_KEY"] = key("new", KEY)
    os.environ["KNOWHERE_TEST_UPDATE_URL"] = f"http://127.0.0.1:{PORT}/u/"
    offer("0.9.0")
    servers = [(("127.0.0.1", PORT), Updates)] + [((HOSTS[n], suspension.PORT), Handler) for n in NAMES]
    for address, handler in servers:
        threading.Thread(target=Server(address, handler).serve_forever, daemon=True).start()
    browser, hands = start(exe, "off", NAMES)
    right = []
    try:
        right = [check(what, bool(result)) for what, result in steps(browser, hands, BENCH / "home", exe)]
    finally:
        if browser.process.poll() is None:
            stop(browser, hands)
        KEY.unlink(missing_ok=True)
        shutil.rmtree(FOLDER, ignore_errors=True)
        recorder.unlink(missing_ok=True)
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
