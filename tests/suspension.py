"""Checks which tabs in the background are paused and unloaded, and which stay.

    python tests\\suspension.py [--exe PATH]

Needs a debug build, which accepts seconds instead of minutes, and psutil. Pages
come from this process, each from its own loopback address. Pages are operated
through UI Automation, so the mouse and the keyboard stay free. Chromium uses
invented media devices instead of the real camera and microphone.
"""

import argparse
import collections
import json
import os
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path

import psutil

import benchmark
from benchmark import BENCH, EXE, Browser, Server

PORT = 18571
PAUSE, UNLOAD = 3, 9
# The tabs, each with its own host. "same" shares the host of "shown".
NAMES = ["shown", "same", "plain", "sound", "form", "frame", "leave", "posted",
         "history", "download", "camera"]
HOSTS = {name: f"127.0.0.{n + 2}" for n, name in enumerate(NAMES)} | {"same": "127.0.0.2"}
INNER = "127.0.0.200"

BODY = {
    "sound": """<button onclick="const c = new AudioContext(), o = c.createOscillator(),
        g = c.createGain(); g.gain.value = 0.001; o.connect(g).connect(c.destination);
        o.start(); go()">Do sound</button>""",
    "form": "<input aria-label='Field form' oninput='go()'>",
    "frame": f"<iframe src='http://{INNER}:{PORT}/inner'></iframe>",
    "leave": """<button onclick="window.addEventListener('beforeunload', e => e.preventDefault());
        go()">Do leave</button>""",
    "posted": "<form method=post action=/post/posted><button>Do posted</button></form>",
    "history": "<button onclick=\"location.href = '/p/history?second'\">Do history</button>",
    "download": "<button onclick=\"location.href = '/slow.bin'; go()\">Do download</button>",
    "camera": """<button onclick="navigator.mediaDevices.getUserMedia({video: true})
        .then(s => { window.s = s; go(); })">Do camera</button>""",
}
SCRIPT = """<script>
setInterval(() => fetch('/beat?%s'), 250);
const go = () => fetch('/done?%s');
</script>"""


class Web:
    def __init__(self):
        self.lock = threading.Condition()
        self.clear()

    def clear(self):
        self.beats, self.loads = collections.Counter(), collections.Counter()
        self.done = set()

    def wait(self, test, what):
        with self.lock:
            if not self.lock.wait_for(test, 30):
                raise TimeoutError(what)


WEB = Web()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, body, kind="text/html; charset=utf-8"):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            self.wfile.write(body)
        except OSError:
            pass  # The page is gone.

    def page(self, name, body):
        with WEB.lock:
            WEB.loads[name] += 1
            WEB.lock.notify_all()
        text = f"<!doctype html><title>Page {name}</title>{SCRIPT % (name, name)}{body}"
        self.reply(text.encode())

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        with WEB.lock:
            WEB.done.add("posted")
        self.page("posted", "Thank you")

    def do_GET(self):
        path, _, query = self.path.partition("?")
        if path in ("/beat", "/done"):
            with WEB.lock:
                if path == "/beat":
                    WEB.beats[query] += 1
                else:
                    WEB.done.add(query)
                WEB.lock.notify_all()
            self.reply(b"")
        elif path == "/inner":
            script = "<script>const go = () => parent.postMessage(1, '*')</script>"
            self.reply(f"{script}<input aria-label='Field frame'>".encode())
        elif path == "/slow.bin":
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", "100000000")
            self.end_headers()
            try:
                while True:
                    self.wfile.write(b"x" * 1000)
                    time.sleep(0.1)
            except OSError:
                pass
        elif path.startswith("/p/"):
            name = path[3:]
            if query:
                with WEB.lock:
                    WEB.done.add("history")
            self.page(name, BODY.get(name, ""))
        else:
            self.reply(b"")


class Hands:
    """Finds elements of the windows by name and uses them."""

    SCRIPT = r"""
[Console]::OutputEncoding=[Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]
while ($line=[Console]::In.ReadLine()) {
  $id,$verb,$name=$line.Split(' ',3)
  try {
    # Menus are windows of their own.
    $mine=New-Object Windows.Automation.PropertyCondition($A::ProcessIdProperty,[int]$id)
    $all=$A::RootElement.FindAll($T::Children,$mine) |
      ForEach-Object { $_.FindAll($T::Descendants,[Windows.Automation.Condition]::TrueCondition) }
    $found=@($all | Where-Object { $_.Current.Name -match $name })
    $ok='none'
    if ($verb -eq 'names') { $ok=($found | ForEach-Object { $_.Current.Name }) -join '|' }
    elseif ($found.Count) {
      if ($verb -eq 'press') {
        # Menu entries with a mark can only be toggled.
        $p=$null
        if ($found[0].TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)) { $p.Invoke() }
        else { $found[0].GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle() }
      }
      else { $found[0].GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('text') }
      $ok='yes'
    }
  } catch { $ok="error $_" }
  [Console]::Out.WriteLine(($ok -replace '[\r\n]+',' '))
}
"""

    def __init__(self, browser):
        self.pid = browser.process.pid
        self.process = subprocess.Popen(
            ["powershell", "-NoProfile", "-Command", self.SCRIPT],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8", bufsize=1)

    def ask(self, verb, name):
        self.process.stdin.write(f"{self.pid} {verb} {name}\n")
        return self.process.stdout.readline().strip()

    def use(self, verb, name):
        answer = "none"
        for _ in range(40):
            answer = self.ask(verb, name)
            if answer == "yes":
                return
            time.sleep(0.25)
        raise RuntimeError(f"cannot {verb} {name}: {answer}; {self.ask('names', '.')[:3000]}")

    def close(self):
        self.process.stdin.close()
        self.process.wait(20)


def select(hands, name):
    known = WEB.loads[name] > 0
    host = HOSTS[name].replace(".", "\\.")
    hands.use("press", f"^Tab (Page {name}\\b|{host}$)" if known else f"^Tab {host}$")


def beats(seconds):
    with WEB.lock:
        before = WEB.beats.copy()
    time.sleep(seconds)
    with WEB.lock:
        return {name: WEB.beats[name] - before[name] for name in NAMES}


def check(what, right):
    print(("ok    " if right else "WRONG ") + what, flush=True)
    return right


def start(exe, mode, names, by_hand=False):
    urls = [f"http://{HOSTS[n]}:{PORT}/p/{n}" for n in names]
    home = benchmark.profile(exe, urls)
    file = home / "Knowhere" / "preferences.json"
    file.write_text(json.dumps(json.loads(file.read_text()) | {"sleep": mode}))
    benchmark.again(home, urls)
    rules = home / "Knowhere" / "Filters" / "custom.txt"
    rules.write_text(rules.read_text() + "127.0.0.1##.adbox\n")
    WEB.clear()
    browser = Browser(exe, home)
    hands = Hands(browser)
    try:
        operate(hands, names, by_hand)
    except BaseException:
        print(hands.ask("names", "^[^ ]")[-1500:])
        stop(browser, hands)
        raise
    return browser, hands


def stop(browser, hands):
    hands.close()
    tree = browser.tree()
    for process in reversed(tree):
        try:
            process.kill()
        except psutil.NoSuchProcess:
            pass
    # Until all have ended, the profile is in use.
    psutil.wait_procs(tree, 60)


def operate(hands, names, by_hand):
    WEB.wait(lambda: WEB.loads["shown"], "first page")
    for name in names[1:]:
        # Tabs without a page have the name of their host.
        hands.use("press", f"^Tab {HOSTS[name]}$".replace(".", "\\."))
        WEB.wait(lambda: WEB.loads[name], name)
        if by_hand:
            continue
        if name in ("form", "frame"):
            hands.use("set", f"^Field {name}$")
        elif name in BODY:
            hands.use("press", f"^Do {name}$")
            if name == "camera":
                # The browser ignores answers that come too fast.
                while "Allow" not in hands.ask("names", "^Allow"):
                    time.sleep(0.25)
                time.sleep(1)
                hands.use("press", "^Allow")
        if name in BODY and name != "frame":
            WEB.wait(lambda: name in WEB.done, f"{name} done")
    if "same" in names:
        # On a slow computer it was unloaded while the other tabs opened.
        select(hands, "same")
    select(hands, "shown")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    parser.add_argument("--only", choices=["pause", "unload"])
    args = parser.parse_args()
    exe = Path(args.exe).resolve()
    BENCH.mkdir(parents=True, exist_ok=True)
    for host in {*HOSTS.values(), INNER}:
        server = Server((host, PORT), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
    os.environ["KNOWHERE_TEST_SLEEP"] = f"{PAUSE},{UNLOAD}"
    os.environ["KNOWHERE_TEST_PERMISSIONS"] = "1"
    names = NAMES
    awake = {"shown", "same", "sound", "form", "frame", "download", "camera"}
    right = []
    for mode in ["pause", "unload"]:
        if args.only not in (None, mode):
            continue
        print(f"--- {mode}")
        browser, hands = start(exe, mode, names)
        try:
            if mode == "unload":
                before = len(browser.tree())
                time.sleep(UNLOAD + 4)
                print(f"processes: {before}, then {len(browser.tree())}")
            else:
                time.sleep(PAUSE + 3)
            count = beats(5)
            for name in names:
                runs = count[name] > 0
                right.append(check(f"{name} {'runs' if runs else 'rests'}", runs == (name in awake)))
            for name in ["plain", "history", "posted", "form", "leave"]:
                loads = WEB.loads[name]
                select(hands, name)
                time.sleep(2)
                again = WEB.loads[name] > loads
                right.append(check(f"{name} runs when selected", beats(2)[name] > 0))
                unloaded = mode == "unload" and name == "plain"
                right.append(check(f"{name} {'loaded again' if again else 'kept its page'}",
                                   again == unloaded))
        finally:
            stop(browser, hands)
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
