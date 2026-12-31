"""Checks the sandbox, hostile downloads, addresses and certificates.

    python tests\\security.py [--exe PATH] [--only TEXT] [--pictures]

Operation is that of suspension.py, so the mouse and the keyboard stay free.
Needs psutil and cryptography. All servers are on loopback addresses. Downloads
are harmless text and go to target\\bench\\files. The certificates are made here
and never enter a certificate store. --pictures saves the browser window with
long addresses to target\\bench.
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import datetime
import ipaddress
import json
import os
import ssl
import subprocess
import threading
import time
from pathlib import Path
from urllib.parse import quote

import psutil

import benchmark
import suspension
from benchmark import BENCH, EXE, Browser, Server, user32
from recovery import notice
from suspension import WEB, Hands, check, stop

PORT, TLS_PORT = 18581, 18582
SITE = "127.0.0.40"
BAD = {"self-signed": "127.0.0.41", "expired": "127.0.0.42", "wrong name": "127.0.0.43"}
FILES = BENCH / "files"
TEMP = BENCH / "temp"
PROGRAM = "is a program"
SENT = [""]

# Windows runs, installs, mounts or connects with these.
RISKY = ["exe", "library-ms", "searchconnector-ms", "theme", "diagcab", "msu", "jnlp", "rdp",
         "ppkg", "wsb", "py", "pyw", "iqy", "slk", "docm", "xlsm", "one", "website"]
CRAFTED = "invoice.exe" + " " * 16 + "x" * 120


class Handler(suspension.Handler):
    def do_GET(self):
        path, _, query = self.path.partition("?")
        if "word=" in query:
            SENT.append(query)
        if self.server.server_port == TLS_PORT:
            with WEB.lock:
                WEB.done.add(f"tls {self.server.server_address[0]}")
            self.reply(b"<title>Reached</title>Reached")
        elif path == "/file":
            body = b"harmless"
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", f"attachment; filename*=UTF-8''{query}")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif path == "/get":
            script = f"<script>setTimeout(() => location.href = '/file?{query}', 300)</script>"
            self.reply(f"<title>Get</title>{script}".encode())
        elif path == "/p/try":
            self.page("try", ATTEMPTS)
        elif path == "/p/sign":
            self.page("sign", SIGN_IN)
        elif path == "/p/title":
            self.page("title", "<script>document.title = 'Page \\u202egnp.knab\\u202c'</script>")
        else:
            super().do_GET()


# Each button starts one attempt to leave the web.
TARGETS = {
    "file": "file:///C:/Windows/win.ini",
    "chrome": "chrome://version/",
    "devtools": "devtools://devtools/bundled/inspector.html",
    "source": "view-source:http://127.0.0.40/",
    "data": "data:text/html,<title>Escaped</title>Escaped",
    "calculator": "calculator:",
}
ATTEMPTS = "".join(
    f"<button onclick=\"{action.replace('URL', repr(url))}; go()\">Do {name} {way}</button>"
    for name, url in TARGETS.items()
    for way, action in {
        "here": "location.href = URL",
        "window": "window.open(URL)",
        "frame": "document.body.append(Object.assign(document.createElement('iframe'), {src: URL}))",
    }.items()
) + "<script>window.open('/p/popup')</script>"


def certificate(folder, name, host, days):
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec

    key = ec.generate_private_key(ec.SECP256R1())
    subject = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, host)])
    now = datetime.datetime.now(datetime.timezone.utc)
    day = datetime.timedelta(days=1)
    made = (
        x509.CertificateBuilder()
        .subject_name(subject).issuer_name(subject).public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - 30 * day).not_valid_after(now + days * day)
        .add_extension(x509.SubjectAlternativeName(
            [x509.IPAddress(ipaddress.ip_address(host))]), False)
        .sign(key, hashes.SHA256())
    )
    file = folder / f"{name}.pem"
    file.write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                          serialization.NoEncryption())
        + made.public_bytes(serialization.Encoding.PEM))
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(file)
    file.unlink()
    return context


def begin(exe, urls):
    home = benchmark.profile(exe, urls)
    FILES.mkdir(exist_ok=True)
    for old in FILES.iterdir():
        os.unlink("\\\\?\\" + os.path.join(os.path.abspath(FILES), old.name))
    file = home / "Knowhere" / "CEF" / "Regular" / "Preferences"
    prefs = json.loads(file.read_text(encoding="utf-8")) if file.exists() else {}
    prefs.setdefault("download", {})["default_directory"] = str(FILES)
    file.write_text(json.dumps(prefs), encoding="utf-8")
    benchmark.again(home, urls)
    WEB.clear()
    browser = Browser(exe, home)
    return browser, Hands(browser)


def files():
    # Chromium collects data in a .tmp file while the question is open.
    return sorted(p.name for p in FILES.iterdir() if p.suffix != ".tmp")


def waits(test, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if test():
            return True
        time.sleep(0.2)
    return False


# ---- Processes ----

LEVELS = {0: "untrusted", 0x1000: "low", 0x2000: "medium", 0x3000: "high"}


def token(pid):
    """The integrity level, and whether the process is in an AppContainer."""
    kernel32, advapi32 = ctypes.windll.kernel32, ctypes.windll.advapi32
    kernel32.OpenProcess.restype = wt.HANDLE
    advapi32.GetSidSubAuthority.restype = ctypes.POINTER(wt.DWORD)
    advapi32.GetSidSubAuthority.argtypes = [ctypes.c_void_p, wt.DWORD]
    process, handle, size = wt.HANDLE(kernel32.OpenProcess(0x1000, False, pid)), wt.HANDLE(), wt.DWORD()
    if not advapi32.OpenProcessToken(process, 8, ctypes.byref(handle)):
        return "no access", None
    data = ctypes.create_string_buffer(256)
    advapi32.GetTokenInformation(handle, 25, data, 256, ctypes.byref(size))
    sid = ctypes.cast(data, ctypes.POINTER(ctypes.c_void_p))[0]
    level = advapi32.GetSidSubAuthority(sid, 0)[0]
    contained = wt.DWORD()
    advapi32.GetTokenInformation(handle, 29, ctypes.byref(contained), 4, ctypes.byref(size))
    kernel32.CloseHandle(handle)
    kernel32.CloseHandle(process)
    return LEVELS.get(level, hex(level)), bool(contained.value)


def processes(exe):
    browser, hands = begin(exe, [f"http://{SITE}:{PORT}/p/plain"])
    try:
        WEB.wait(lambda: WEB.loads["plain"], "page")
        time.sleep(3)
        seen = {}
        lines = []
        for process in browser.tree():
            try:
                line = process.cmdline()
            except (psutil.Error, ProcessLookupError):
                continue
            lines.append(" ".join(line))
            kind = next((a[7:] for a in line if a.startswith("--type=")), "browser")
            service = next((a.split("=")[1] for a in line if a.startswith("--utility-sub-type=")), "")
            level, contained = token(process.pid)
            seen.setdefault((kind, service), set()).add(level)
            print(f"      {kind} {service}: {level}{', AppContainer' if contained else ''}")
        # A page process starts at low and gives that up before it gets a page.
        loaders = {}

        def settled():
            for process in browser.tree():
                try:
                    if "--type=renderer" in process.cmdline():
                        level = token(process.pid)[0]
                        if loaders.setdefault(process.pid, level) != level:
                            print(f"      renderer {process.pid}: {loaders[process.pid]}, then {level}")
                            loaders[process.pid] = level
                except (psutil.Error, ProcessLookupError):
                    loaders.pop(process.pid, None)
            return loaders and set(loaders.values()) == {"untrusted"}

        # A renderer starts at "low" and gives that up before it is handed a page. One that
        # is still "low" must therefore hold no page: the page has to survive its end.
        if not waits(settled, 20):
            for pid in [pid for pid, level in loaders.items() if level == "low"]:
                late = psutil.Process(pid)
                print(f"      renderer {pid} still low: {time.time() - late.create_time():.0f} s old, "
                      f"{late.num_threads()} threads, {sum(late.cpu_times()[:2]):.2f} s of work, "
                      f"{late.memory_info().private >> 20} MB")
                late.kill()
                late.wait(30)
                del loaders[pid]
                time.sleep(1)
                beats = WEB.beats["plain"]
                time.sleep(3)
                print(f"      the page went on for {WEB.beats['plain'] - beats} beats without it")
                if WEB.beats["plain"] == beats:
                    loaders[pid] = "low, with a page"
        yield f"page processes are untrusted {sorted(loaders.values())}", \
            bool(loaders) and set(loaders.values()) == {"untrusted"}
        yield "the GPU process is restricted", seen.get(("gpu-process", ""), set()) <= {"low", "untrusted"}
        yield "no process runs without its sandbox", not any("--no-sandbox" in line for line in lines)
        yield "no debugging port", not any("remote-debugging" in line for line in lines)
        mine = {p.pid for p in browser.tree()}
        listening = [c.laddr for c in psutil.net_connections("tcp")
                     if c.pid in mine and c.status == psutil.CONN_LISTEN]
        yield f"nothing listens {listening or ''}", not listening
    finally:
        stop(browser, hands)


# ---- Downloads ----

# Waits for a button and presses it at once, as a click on its way would.
EARLY = r"""
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$A=[Windows.Automation.AutomationElement]
$mine=New-Object Windows.Automation.PropertyCondition($A::ProcessIdProperty,[int]$args[0])
$window=$A::RootElement.FindFirst([Windows.Automation.TreeScope]::Children,$mine)
$name=New-Object Windows.Automation.PropertyCondition($A::NameProperty,[string]$args[1])
'ready'
$end=(Get-Date).AddSeconds(15)
while ((Get-Date) -lt $end) {
  $b=$window.FindFirst([Windows.Automation.TreeScope]::Descendants,$name)
  if ($b) { try { $b.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); 'pressed'; break } catch {} }
}
"""


def early(browser, name, action):
    file = TEMP / "early.ps1"
    file.write_text(EARLY)
    process = subprocess.Popen(
        ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(file),
         str(browser.process.pid), name], stdout=subprocess.PIPE, text=True)
    process.stdout.readline()
    action()
    return process.communicate(timeout=30)[0].strip() == "pressed"


def downloads(exe):
    # Chromium allows a page one download without a click, so each has its tab.
    names = ["note.txt", "early.exe", CRAFTED, *(f"kind.{r}" for r in RISKY)]
    urls = [f"http://{SITE}:{PORT}/get?{quote(n)}" for n in names]
    browser, hands = begin(exe, urls)
    following = "^Tab " + SITE.replace(".", "\\.") + "$"
    try:
        yield "an ordinary file is saved without a question", waits(lambda: files() == ["note.txt"])
        mark = Path(f"{FILES / 'note.txt'}:Zone.Identifier")
        yield "and marked as coming from the internet", waits(
            lambda: os.path.exists(mark) and "ZoneId=3" in mark.read_text())

        button = f"Download anyway. early.exe from {SITE} is a program and could harm this computer."
        pressed = early(browser, button, lambda: hands.use("press", following))
        time.sleep(2)
        ignored = pressed and files() == ["note.txt"]
        yield "a click right when the question appears is ignored", ignored
        if ignored:
            hands.use("press", "^Download anyway")
        yield "a later one downloads", waits(lambda: "early.exe" in files())

        hands.use("press", following)
        asked = notice(hands, PROGRAM, 5) is not None
        found = [n for n in files() if "invoice" in n]
        yield f"a long name does not hide a program {found or ''}", not found
        yield "the end of another download leaves the question alone", asked
        silent = []
        for risky in RISKY:
            hands.use("press", following)
            if not waits(lambda: f"kind.{risky} " in hands.ask("names", PROGRAM), 5):
                silent.append(risky)
        yield f"risky types are asked about {silent or ''}", not silent
    finally:
        stop(browser, hands)


# ---- Addresses ----


def calculators():
    return {p.pid for p in psutil.process_iter(["name"]) if "calc" in (p.info["name"] or "").lower()}


def addresses(exe):
    before = calculators()
    browser, hands = begin(exe, [f"http://{SITE}:{PORT}/p/try"])
    try:
        WEB.wait(lambda: WEB.loads["try"], "page")
        time.sleep(1)
        yield "no window without a click", WEB.loads["popup"] == 0
        for name in TARGETS:
            for way in ["here", "window", "frame"]:
                WEB.done.clear()
                hands.use("press", f"^Do {name} {way}$")
                WEB.wait(lambda: "try" in WEB.done, f"{name} {way}")
                time.sleep(1)
                beats = WEB.beats["try"]
                time.sleep(1)
                all_names = hands.ask("names", ".")
                tabs = hands.ask("names", "^Tab Page|^Tab [^m]").split("|")
                shown = "16-bit app" in all_names or "Command Line" in all_names
                yield f"{name} {way}", (
                    WEB.beats["try"] > beats and WEB.loads["try"] == 1 and len(tabs) == 1 and not shown)
        yield "no other program was started", calculators() <= before
    finally:
        stop(browser, hands)


# ---- Certificates ----


def certificates(exe):
    urls = [f"http://{SITE}:{PORT}/p/plain", *(f"https://{h}:{TLS_PORT}/" for h in BAD.values())]
    browser, hands = begin(exe, urls)
    try:
        WEB.wait(lambda: WEB.loads["plain"], "page")
        for name, host in BAD.items():
            hands.use("press", f"^Tab {host}$".replace(".", "\\."))
            yield f"{name}: load failed", notice(hands, "Load failed", 15) is not None
            time.sleep(1)
            yield f"{name}: not shown as secure", hands.ask("names", "^Secure$") == ""
            yield f"{name}: nothing was requested", f"tls {host}" not in WEB.done
    finally:
        stop(browser, hands)


# ---- Texts of pages ----


def picture(browser, name):
    from PIL import Image

    gdi = ctypes.windll.gdi32
    for f in (user32.GetDC, gdi.CreateCompatibleDC, gdi.CreateCompatibleBitmap):
        f.restype = wt.HANDLE
    box = wt.RECT()
    hwnd = wt.HWND(browser.hwnd)
    user32.GetWindowRect(hwnd, ctypes.byref(box))
    width, height = box.right - box.left, box.bottom - box.top
    screen = wt.HDC(user32.GetDC(None))
    memory = wt.HDC(gdi.CreateCompatibleDC(screen))
    bitmap = wt.HBITMAP(gdi.CreateCompatibleBitmap(screen, width, height))
    gdi.SelectObject(memory, bitmap)
    user32.PrintWindow(hwnd, memory, 2)
    data = ctypes.create_string_buffer(width * height * 4)
    head = (wt.DWORD * 10)(40, width, 2**32 - height, 1 | 32 << 16)
    gdi.GetDIBits(memory, bitmap, 0, height, data, head, 0)
    gdi.DeleteObject(bitmap)
    gdi.DeleteDC(memory)
    user32.ReleaseDC(None, screen)
    Image.frombuffer("RGB", (width, height), data, "raw", "BGRX").crop(
        (0, 0, width, min(height, 260))).save(BENCH / name)


LONG = {
    "host": "http://accounts.google.com." + "a-long-part-of-the-name." * 5 + f"localhost:{PORT}/p/plain",
    "path": f"http://{SITE}:{PORT}/p/plain?" + "x" * 150 + "/https://accounts.google.com/signin",
}


def texts(exe):
    browser, hands = begin(exe, [f"http://{SITE}:{PORT}/p/title"])
    try:
        WEB.wait(lambda: WEB.loads["title"], "page")
        yield "the tab has its title", notice(hands, "knab", 10) is not None
        names = hands.ask("names", "^Tab .*knab")
        yield "no reordering in the tab", names and "\u202e" not in names
        title = ctypes.create_unicode_buffer(400)
        user32.GetWindowTextW(wt.HWND(browser.hwnd), title, 400)
        yield "nor in the window title", "knab" in title.value and "\u202e" not in title.value
    finally:
        stop(browser, hands)


MENU = r"""
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$A=[Windows.Automation.AutomationElement]
$mine=New-Object Windows.Automation.PropertyCondition($A::ProcessIdProperty,[int]$args[0])
$item=New-Object Windows.Automation.PropertyCondition($A::ControlTypeProperty,[Windows.Automation.ControlType]::MenuItem)
$A::RootElement.FindAll([Windows.Automation.TreeScope]::Children,$mine) |
  ForEach-Object { $_.FindAll([Windows.Automation.TreeScope]::Descendants,$item) } |
  ForEach-Object { $_.Current.Name }
"""


def shown_page(browser):
    """The window of the page, which takes messages without the mouse."""
    pages = []
    found = ctypes.WINFUNCTYPE(ctypes.c_bool, wt.HWND, wt.LPARAM)

    def visit(hwnd, _):
        name = ctypes.create_unicode_buffer(100)
        user32.GetClassNameW(wt.HWND(hwnd), name, 100)
        if name.value == "Chrome_RenderWidgetHostHWND" and user32.IsWindowVisible(wt.HWND(hwnd)):
            pages.append(hwnd)
        return True

    user32.EnumChildWindows(wt.HWND(browser.hwnd), found(visit), 0)
    return wt.HWND(pages[0])


def menu(exe):
    browser, hands = begin(exe, [f"http://{SITE}:{PORT}/p/plain"])
    try:
        WEB.wait(lambda: WEB.loads["plain"], "page")
        time.sleep(2)
        page = shown_page(browser)
        for message, keys in ((0x204, 2), (0x205, 0)):
            user32.PostMessageW(page, message, keys, 200 << 16 | 200)
        time.sleep(1)
        file = TEMP / "menu.ps1"
        file.write_text(MENU)
        items = subprocess.run(
            ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(file),
             str(browser.process.pid)], capture_output=True, text=True).stdout.split("\n")
        items = [i.strip() for i in items if i.strip()]
        print("     ", items)
        yield "a page has a menu", bool(items)
        yield "that does not write the page to a file", items and not any("ource" in i for i in items)
    finally:
        stop(browser, hands)


# ---- Credentials ----

SIGN_IN = """<style>input, button { position: fixed; left: 0; width: 300px; height: 80px }</style>
<form action="/p/plain"><input name="mail" autocomplete="username" style="top: 0">
<input name="town" style="top: 100px"><input name="word" type="password" style="top: 200px">
<button style="top: 300px">Do sign in</button></form>
<script>document.cookie = 'mark=cookiesecret; max-age=9999'</script>"""


def credentials(exe):
    import shutil
    import sqlite3

    browser, hands = begin(exe, [f"http://{SITE}:{PORT}/p/sign"])
    try:
        WEB.wait(lambda: WEB.loads["sign"], "page")
        time.sleep(1)
        page = shown_page(browser)

        def click(y):
            for message, keys in ((0x200, 0), (0x201, 1), (0x202, 0)):
                user32.PostMessageW(page, message, keys, y << 16 | 60)
            time.sleep(0.5)

        for y, value in ((40, "mailsecret"), (140, "townsecret"), (240, "wordsecret")):
            click(y)
            for letter in value:
                key = ord(letter.upper())
                for message, code in ((0x100, key), (0x101, key)):
                    user32.PostMessageW(page, message, code, 1 if message != 0x101 else 0xC0000001)
                time.sleep(0.03)
        time.sleep(0.5)
        click(340)
        WEB.wait(lambda: WEB.loads["plain"], "next page")
        time.sleep(35)  # Chromium writes cookies every 30 s.
        yield f"the form was filled in {SENT[-1]}", "word=wordsecret" in SENT[-1]
        yield "nothing offers to save the password", hands.ask("names", "(?i)save|password") == ""
    finally:
        stop(browser, hands)
    folder = BENCH / "home" / "Knowhere" / "CEF" / "Regular"
    stored = {}
    for name, table in (("Login Data", "logins"), ("Web Data", "autofill"),
                        ("Network/Cookies", "cookies")):
        copy = TEMP / "copy.sqlite"
        for _ in range(40):  # The engine ends a little after the window.
            try:
                shutil.copy(folder / name, copy)
                break
            except PermissionError:
                time.sleep(0.25)
        db = sqlite3.connect(copy)
        stored[table] = db.execute(f"SELECT * FROM {table}").fetchall()
        db.close()
        copy.unlink()
    yield "no password is stored", not stored["logins"]
    yield f"no form entry is stored {[row[:2] for row in stored['autofill']] or ''}", not stored["autofill"]
    text = repr(stored["cookies"])
    yield "cookies are stored encrypted", "mark" in text and "cookiesecret" not in text
    print("      cookie prefix", {v[:3] for row in stored["cookies"] for v in row if isinstance(v, bytes) and v})


def pictures(exe):
    for name, url in LONG.items():
        browser, hands = begin(exe, [url])
        try:
            WEB.wait(lambda: WEB.loads["plain"], "page")
            user32.SetWindowPos(wt.HWND(browser.hwnd), None, 0, 0, 300, 500, 0x16)
            time.sleep(2)
            picture(browser, f"long-{name}.png")
            print(name, "|", hands.ask("names", "^(Secure|Not secure|Unverified|Address)"))
        finally:
            stop(browser, hands)


GROUPS = {"processes": processes, "downloads": downloads, "addresses": addresses,
          "certificates": certificates, "texts": texts, "menu": menu,
          "credentials": credentials}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    parser.add_argument("--only", choices=GROUPS)
    parser.add_argument("--pictures", action="store_true")
    args = parser.parse_args()
    exe = Path(args.exe).resolve()
    TEMP.mkdir(parents=True, exist_ok=True)
    os.environ["TMP"] = os.environ["TEMP"] = str(TEMP)
    server = Server((SITE, PORT), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    local = Server(("127.0.0.1", PORT), Handler)
    threading.Thread(target=local.serve_forever, daemon=True).start()
    for name, host in BAD.items():
        server = Server((host, TLS_PORT), Handler)
        wrong = "127.0.0.99" if name == "wrong name" else host
        context = certificate(TEMP, name, wrong, -1 if name == "expired" else 30)
        server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
        server.handle_error = lambda *_: None
        threading.Thread(target=server.serve_forever, daemon=True).start()
    if args.pictures:
        return pictures(exe)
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
