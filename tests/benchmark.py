"""Startup, memory, CPU, navigation and shutdown benchmarks for the browser.

    python tests\\benchmark.py run NAME [--exe PATH] [--runs N] [--only TEXT]
    python tests\\benchmark.py compare NAME NAME

Needs Windows and `pip install psutil`. Results go to target\\bench\\NAME.json.
All pages come from this process, over 127.0.0.1. The browser uses a disposable
profile, and downloads its filter lists into it once. Tabs are selected through
UI Automation, so the mouse and the keyboard stay free, but the windows appear
on the screen, in front of all others: Chromium draws nothing in a covered window,
and the pages report only after they were drawn. Compare only results from the same machine and power source.
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import statistics
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from socketserver import TCPServer

import psutil

ROOT = Path(__file__).resolve().parent.parent
BENCH = ROOT / "target" / "bench"
EXE = ROOT / "target" / "cef-probe" / "debug" / "browser_app.exe"
PORT = 18570
BASE = f"http://127.0.0.1:{PORT}"
NAVIGATIONS = 30
REQUESTS = 2000
SETTLE = 12
SAMPLE = 10

user32 = ctypes.windll.user32
WM_CLOSE = 0x10

# ---- Pages ----

MARK = """<script>
const mark = (name, value) => fetch('/mark?' + name + '=' + (value ?? 0));
addEventListener('load', () => requestAnimationFrame(() => setTimeout(() => {%s})));
</script>"""


def page(title, body, done):
    return f"<!doctype html><title>{title}</title>{MARK % done}<body>{body}".encode()


def tab_page(n):
    rows = "".join(f'<p class="row r{i}" id="i{i}">Row {i} of tab {n}</p>' for i in range(1500))
    work = (
        "<script>window.data = Array.from({length: 200000}, (_, i) => ({i}));"
        "setInterval(() => { document.title = 'Tab %d'; }, 1000);</script>" % n
    )
    return page(f"Tab {n}", rows + work, f"mark('tab{n}')")


def nav_page(n):
    parts = [f'<script src="/r/{n}-{i}.js"></script>' for i in range(20)]
    parts += [f'<img src="/r/{n}-{i}.svg">' for i in range(20)]
    parts += [f'<img src="/ad/{n}-{i}.svg">' for i in range(10)]
    follow = f"location.href = '/nav/{n + 1}'" if n < NAVIGATIONS else "mark('nav')"
    return page(f"Page {n}", "".join(parts), follow)


MANY = """
const started = performance.now();
let next = 0;
const one = async () => {
    while (next < %d) {
        const i = next++;
        try { await (await fetch((i %% 5 ? '/r/' : '/ad/') + i + '.txt')).text(); } catch {}
    }
};
Promise.all(Array.from({length: 6}, one)).then(() => mark('many', performance.now() - started));
""" % REQUESTS


class Marks:
    def __init__(self):
        self.ready = threading.Condition()
        self.seen = {}

    def clear(self):
        with self.ready:
            self.seen.clear()

    def add(self, name, value):
        with self.ready:
            self.seen.setdefault(name, (time.perf_counter(), value))
            self.ready.notify_all()

    def wait(self, name, timeout=60):
        with self.ready:
            if not self.ready.wait_for(lambda: name in self.seen, timeout):
                raise TimeoutError(name)
            return self.seen[name]


MARKS = Marks()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def log_message(self, *_):
        pass

    def do_GET(self):
        path, _, query = self.path.partition("?")
        kind, body = "text/html; charset=utf-8", b""
        if path == "/mark":
            name, _, value = query.partition("=")
            MARKS.add(name, float(value))
        elif path.startswith("/tab/"):
            body = tab_page(int(path[5:]))
        elif path.startswith("/nav/"):
            n = int(path[5:])
            if n == 0:
                MARKS.add("nav0", 0)
            body = nav_page(n)
        elif path == "/many":
            body = page("Many requests", "", MANY)
        elif path.startswith("/ad/"):
            MARKS.add("leak", 0)
        elif path.endswith(".svg"):
            kind = "image/svg+xml"
            body = b'<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>'
        elif path.endswith(".js"):
            kind, body = "text/javascript", b"window.n = (window.n || 0) + 1;"
        else:
            kind, body = "text/plain", b"x" * 200
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)


class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 128

    def server_bind(self):
        # Without looking up the name of the address, which can take seconds.
        TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


# ---- Browser ----


class Selector:
    """Presses tab buttons through UI Automation."""

    SCRIPT = r"""
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]
while ($line=[Console]::In.ReadLine()) {
  $hwnd,$name=$line.Split(' ',2)
  $ok='no'
  $all=$A::FromHandle([IntPtr][int64]$hwnd).FindAll($T::Descendants,
    (New-Object Windows.Automation.PropertyCondition($A::ControlTypeProperty,[Windows.Automation.ControlType]::Button)))
  $found=@($all | Where-Object { $_.Current.Name -match $name })
  if ($found.Count) {
    try { $found[0].GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); $ok='yes' } catch { $ok="$_" -replace '\s+',' ' }
  }
  [Console]::Out.WriteLine($ok)
}
"""

    def __init__(self):
        self.process = subprocess.Popen(
            ["powershell", "-NoProfile", "-Command", self.SCRIPT],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            bufsize=1,
        )

    def press(self, hwnd, name):
        self.process.stdin.write(f"{hwnd} {name}\n")
        answer = self.process.stdout.readline().strip()
        if answer != "yes":
            raise RuntimeError(f"cannot press {name}: {answer}")

    def open_next(self, hwnd, mark):
        # The button may be replaced while it is pressed, or belong to the tab
        # before, which has no title yet.
        for _ in range(6):
            try:
                self.press(hwnd, "^Tab 127\\.0\\.0\\.1$")
                return MARKS.wait(mark, 10)
            except (RuntimeError, TimeoutError) as error:
                time.sleep(0.5)
                # A press can work and still report an error.
                if mark in MARKS.seen:
                    return None
                print(f"{mark} again: {error}", flush=True)
        raise TimeoutError(mark)

    def close(self):
        self.process.stdin.close()
        self.process.wait(20)


def window_of(pid):
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(hwnd, _):
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumWindows(each, 0)
    return found[0] if found else None


OPEN = []


def end_all():
    """After a failure, a browser that is left would block the next run."""
    for browser in OPEN:
        if browser.process.poll() is None:
            for process in reversed(browser.tree()):
                try:
                    process.kill()
                except psutil.NoSuchProcess:
                    pass


class Browser:
    in_front = False

    def __init__(self, exe, home):
        env = os.environ | {"LOCALAPPDATA": str(home)}
        self.started = time.perf_counter()
        self.process = subprocess.Popen([str(exe)], env=env, cwd=exe.parent)
        while not (hwnd := window_of(self.process.pid)):
            if self.process.poll() is not None:
                raise RuntimeError(f"browser ended with {self.process.returncode}")
            if time.perf_counter() - self.started > 60:
                raise TimeoutError("no window")
            time.sleep(0.002)
        self.hwnd = hwnd
        self.window_ms = (time.perf_counter() - self.started) * 1000
        OPEN.append(self)
        if self.in_front:
            # Without taking the focus, moving or changing the size.
            user32.SetWindowPos(wt.HWND(hwnd), wt.HWND(-1), 0, 0, 0, 0, 0x13)
        self.main = psutil.Process(self.process.pid)

    def since_start(self, name):
        return (MARKS.wait(name)[0] - self.started) * 1000

    def tree(self):
        return [self.main, *self.main.children(recursive=True)]

    def cpu(self):
        times = self.main.cpu_times()
        return times.user + times.system

    def memory_mb(self):
        return sum(p.memory_info().private for p in self.tree()) / 2**20

    def sample_cpu(self, seconds):
        """Percent of one processor, for all processes and for the main one."""

        def total():
            return {p.pid: sum(p.cpu_times()[:2]) for p in self.tree()}

        before = total()
        time.sleep(seconds)
        after = total()
        used = {pid: t - before.get(pid, t) for pid, t in after.items()}
        return (100 * sum(used.values()) / seconds, 100 * used[self.main.pid] / seconds)

    def close(self):
        started = time.perf_counter()
        user32.PostMessageW(self.hwnd, WM_CLOSE, 0, 0)
        code = self.process.wait(60)
        if code != 0:
            raise RuntimeError(f"browser ended with {code}")
        return (time.perf_counter() - started) * 1000


# ---- Profiles ----


def seed(exe):
    """A profile with both filter lists, compiled."""
    home = BENCH / "seed"
    lists = home / "Knowhere" / "Filters"
    names = ["list.txt", "engine.dat", "trackers.txt", "trackers.dat"]
    if not all((lists / n).exists() for n in names):
        print("Downloading the filter lists into the disposable profile")
        shutil.rmtree(home, ignore_errors=True)
        home.mkdir(parents=True)
        browser = Browser(exe, home)
        limit = time.time() + 180
        while not all((lists / n).exists() for n in names):
            if time.time() > limit:
                raise TimeoutError("filter lists")
            time.sleep(1)
        time.sleep(3)
        browser.close()
    return home


def profile(exe, urls, active=0):
    home = BENCH / "home"
    for _ in range(120):
        shutil.rmtree(home, ignore_errors=True)
        if not home.exists():
            break
        time.sleep(0.5)
    shutil.copytree(seed(exe), home)
    data = home / "Knowhere"
    (data / "Filters" / "custom.txt").write_text("||127.0.0.1^*/ad/\n||127.0.0.1/ad/\n")
    session = {
        "version": 1,
        "unclean": False,
        "tabs": urls,
        "active": active,
        "closed": [],
    }
    (data / "session.json").write_text(json.dumps(session))
    file = data / "preferences.json"
    prefs = json.loads(file.read_text())
    # In the column, every tab has a button that can be pressed.
    prefs["vertical_tabs"] = True
    file.write_text(json.dumps(prefs))
    # Compile with the custom rules before anything is measured.
    Browser(exe, home).close()
    (data / "session.json").write_text(json.dumps(session))
    MARKS.clear()
    return home


def again(home, urls):
    file = home / "Knowhere" / "session.json"
    session = json.loads(file.read_text())
    session.update(unclean=False, tabs=urls, active=0, closed=[], pinned=0, groups=[])
    file.write_text(json.dumps(session))
    MARKS.clear()


# ---- Measurements ----


def startup(exe, runs, add):
    urls = [f"{BASE}/tab/0"]
    home = profile(exe, urls)
    for _ in range(runs):
        again(home, urls)
        browser = Browser(exe, home)
        add("startup.window_ms", browser.window_ms)
        add("startup.first_page_ms", browser.since_start("tab0"))
        time.sleep(1.5)
        add("startup.main_cpu_ms", browser.cpu() * 1000)
        add("shutdown.1_tab_ms", browser.close())


def navigation(exe, runs, add):
    urls = [f"{BASE}/nav/0"]
    home = profile(exe, urls)
    for _ in range(runs):
        again(home, urls)
        browser = Browser(exe, home)
        begin = MARKS.wait("nav0")[0]
        cpu = browser.cpu()
        end = MARKS.wait("nav")[0]
        add("navigation.per_page_ms", (end - begin) * 1000 / NAVIGATIONS)
        add("navigation.main_cpu_ms_per_page", (browser.cpu() - cpu) * 1000 / NAVIGATIONS)
        if "leak" in MARKS.seen:
            raise RuntimeError("a blocked request reached the server")
        browser.close()


def requests(exe, runs, add):
    urls = [f"{BASE}/many"]
    home = profile(exe, urls)
    for _ in range(runs):
        again(home, urls)
        browser = Browser(exe, home)
        cpu = browser.cpu()
        ms = MARKS.wait("many", 180)[1]
        add("requests.per_1000_ms", ms * 1000 / REQUESTS)
        add("requests.main_cpu_ms_per_1000", (browser.cpu() - cpu) * 1e6 / REQUESTS)
        if "leak" in MARKS.seen:
            raise RuntimeError("a blocked request reached the server")
        browser.close()


def tabs(count):
    def measure(exe, runs, add):
        urls = [f"{BASE}/tab/{n}" for n in range(count)]
        home = profile(exe, urls)
        selector = Selector()
        for _ in range(max(1, runs // 3)):
            again(home, urls)
            browser = Browser(exe, home)
            MARKS.wait("tab0")
            # The other tabs have no title yet, and get theirs one by one.
            for n in range(1, count):
                selector.open_next(browser.hwnd, f"tab{n}")
            time.sleep(SETTLE)
            add(f"tabs{count}.processes", len(browser.tree()))
            add(f"tabs{count}.memory_mb", browser.memory_mb())
            everything, main = browser.sample_cpu(SAMPLE)
            add(f"tabs{count}.cpu_percent", everything)
            add(f"tabs{count}.main_cpu_percent", main)
            add(f"tabs{count}.shutdown_ms", browser.close())
        selector.close()

    return measure


SUITES = {
    "startup": startup,
    "navigation": navigation,
    "requests": requests,
    "tabs1": tabs(1),
    "tabs10": tabs(10),
    "tabs30": tabs(30),
}


def run(args):
    exe = Path(args.exe).resolve()
    BENCH.mkdir(parents=True, exist_ok=True)
    values = {}
    started = time.time()
    server = Server(("127.0.0.1", PORT), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    for name, measure in SUITES.items():
        if args.only and args.only not in name:
            continue
        measure(exe, args.runs, lambda key, value: values.setdefault(key, []).append(value))
        print(f"{name} done after {time.time() - started:.0f} s", flush=True)
    server.shutdown()
    power = psutil.sensors_battery()
    result = {
        "exe": str(exe),
        "date": time.strftime("%Y-%m-%d %H:%M"),
        "plugged_in": power.power_plugged if power else None,
        "values": values,
    }
    (BENCH / f"{args.name}.json").write_text(json.dumps(result, indent=1))
    show(values)


def show(values):
    for key, all_values in values.items():
        middle = statistics.median(all_values)
        print(f"{key:<36} {middle:>9.1f}   {min(all_values):.1f} to {max(all_values):.1f}")


def compare(args):
    before, after = (
        json.loads((BENCH / f"{n}.json").read_text())["values"] for n in (args.before, args.after)
    )
    print(f"{'median':<36} {args.before:>12} {args.after:>12}   change")
    for key in before:
        if key in after:
            a, b = statistics.median(before[key]), statistics.median(after[key])
            change = f"{100 * (b - a) / a:+.0f}%" if a else ""
            print(f"{key:<36} {a:>12.1f} {b:>12.1f}   {change}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    one = commands.add_parser("run")
    one.add_argument("name")
    one.add_argument("--exe", default=EXE)
    one.add_argument("--runs", type=int, default=9)
    one.add_argument("--only")
    one.set_defaults(call=run)
    two = commands.add_parser("compare")
    two.add_argument("before")
    two.add_argument("after")
    two.set_defaults(call=compare)
    args = parser.parse_args()
    Browser.in_front = True
    # Keep the screen on.
    ctypes.windll.kernel32.SetThreadExecutionState(0x80000003)
    try:
        args.call(args)
    finally:
        end_all()


if __name__ == "__main__":
    main()
