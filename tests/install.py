"""Installs, updates and removes test versions of the browser.

    python tests\\install.py FOLDER KEY_FILE

FOLDER holds the installers of 0.1.0 and 0.2.0, both built by release.ps1 with
settings for tests: the address http://127.0.0.1:18574/, the public key that
belongs to KEY_FILE, and a name and app_id of their own. docs/RELEASING.md shows
how. Programs and data go to target\\bench, and the installed browser of the
user is not touched. The entries in the Start menu and in the list of apps are
removed again. Windows of the browser and of the installer appear.
"""

import os
import shutil
import subprocess
import sys
import threading
import time
import types
import winreg
from http.server import SimpleHTTPRequestHandler
from pathlib import Path

import psutil

import benchmark
import suspension
from benchmark import BENCH, EXE, ROOT, Server, window_of
from recovery import notice
from suspension import HOSTS, WEB, Handler, Hands, check

NAMES = ["shown", "plain"]
TITLE = "Knowhere Test"
APP_ID = "{5E1D1C5E-7E57-4B52-9C55-000000000001}"
UNINSTALL = rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1"
APP = BENCH / "installed app"
PROGRAM = APP / "Knowhere.exe"
PROFILE = "My Work"
SHORTCUT = Path(os.environ["APPDATA"]) / f"Microsoft/Windows/Start Menu/Programs/{TITLE}.lnk"
# The second one is from before the browser got its name.
REAL = [Path(os.environ["LOCALAPPDATA"]) / name for name in ("Knowhere", "PrivacyBrowser")]


def listing(folder):
    """Names, sizes and times only. The content is private."""
    found = {}
    for path in folder.rglob("*"):
        try:
            info = path.stat()
        except OSError:
            continue
        if path.is_file():
            found[str(path)] = (info.st_size, info.st_mtime_ns)
    return found


def registered():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL) as key:
            return winreg.QueryValueEx(key, "DisplayVersion")[0]
    except FileNotFoundError:
        return None


def run(program, *arguments):
    return subprocess.run([str(program), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", *arguments],
                          timeout=300).returncode


def soon(condition, seconds=20):
    end = time.time() + seconds
    while not condition() and time.time() < end:
        time.sleep(0.5)
    return condition()


def uninstall(*arguments):
    code = run(APP / "unins000.exe", *arguments)
    # A copy of the uninstaller deletes the last files and then the data.
    if code == 0:
        soon(lambda: not registered() and not APP.exists())
    return code


def running():
    """The main process of the installed browser."""
    for process in psutil.process_iter(["exe", "cmdline"]):
        if process.info["exe"] and Path(process.info["exe"]) == PROGRAM:
            if not any("--type=" in part for part in process.info["cmdline"] or []):
                return process
    return None


def attach(seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        process = running()
        if process and window_of(process.pid):
            return process, Hands(types.SimpleNamespace(process=process))
        time.sleep(0.5)
    raise TimeoutError("the browser did not start")


def close(process, hands):
    hands.close()
    benchmark.user32.PostMessageW(window_of(process.pid), benchmark.WM_CLOSE, 0, 0)
    process.wait(60)


def sums():
    return {name: size for name, size in listing(APP).items() if not name.endswith((".dat", ".log"))}


def steps(folder, key, home):
    first = folder / "Knowhere-0.1.0-x64-setup.exe"
    second = folder / "Knowhere-0.2.0-x64-setup.exe"
    data = home / "Knowhere"
    yield "installed without administrator", run(first, f"/DIR={APP}") == 0 and PROGRAM.exists()
    yield "in the list of apps", registered() == "0.1.0"
    yield "in the Start menu", SHORTCUT.exists()

    before = sums()
    subprocess.Popen([str(PROGRAM), f"--profile={PROFILE}"])
    process, hands = attach()
    WEB.wait(lambda: WEB.loads["shown"], "first page")
    yield "the installed browser shows a page", True
    yield "setup refuses while it runs", run(first) != 0
    yield "uninstall refuses while it runs", uninstall() != 0 and registered() == "0.1.0"
    yield "nothing was changed", sums() == before

    yield "update offered", notice(hands, "Version 0.2.0 of the browser is available", 90) is not None
    hands.use("press", "^Continue\\.")
    yield "downloaded", notice(hands, "Version 0.2.0 is ready", 60) is not None
    WEB.clear()
    old = process.pid
    hands.use("press", "^Continue\\.")
    hands.close()
    begin = time.time()
    process.wait(60)
    process, hands = attach(120)
    print(f"      back after {time.time() - begin:.0f} s")
    yield "updated and started again", process.pid != old and registered() == "0.2.0"
    yield "with the same profile", f"--profile={PROFILE}" in process.cmdline()
    WEB.wait(lambda: WEB.loads["shown"], "page after the update")
    yield "with its tabs", len(hands.ask("names", "^Close (Page|127)").split("|")) == len(NAMES)
    hands.use("press", "^Menu$")
    hands.use("press", "^Settings")
    time.sleep(1)
    yield "the new version runs", "0.2.0" in hands.ask("names", "^Knowhere [0-9]")
    yield "the installer was deleted", not list((data / "Updates").glob("*.exe"))
    close(process, hands)

    before = sums()
    yield "the older version is refused", run(first) != 0 and registered() == "0.2.0" and sums() == before
    yield "the same version can repair", run(second) == 0 and registered() == "0.2.0"

    yield "removed", uninstall() == 0 and registered() is None and not PROGRAM.exists() and not SHORTCUT.exists()
    yield "no program file is left", not APP.exists()
    yield "no update files are left", soon(lambda: not (data / "Updates").exists())
    time.sleep(3)
    yield "the data stays", (data / "Profiles" / PROFILE / "session.json").exists()
    run(second, f"/DIR={APP}")
    yield "removed with the data", uninstall("/DELETEDATA=1") == 0 and soon(lambda: not data.exists()) and home.exists()


def main():
    folder, key = (Path(p).resolve() for p in sys.argv[1:])
    if registered() or running():
        raise SystemExit("A test version is still installed.")
    real = {k: v for folder in REAL for k, v in listing(folder).items()}
    for name in NAMES:
        server = Server((HOSTS[name], suspension.PORT), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
    files = BENCH / "offered"
    shutil.rmtree(files, ignore_errors=True)
    shutil.rmtree(APP, ignore_errors=True)
    files.mkdir(parents=True)
    installer = files / "Knowhere-0.2.0-x64-setup.exe"
    shutil.copy(folder / installer.name, installer)
    subprocess.run(["cargo", "run", "-q", "--locked", "-p", "browser-update", "--example", "release_key", "--",
                    "sign", str(key), "0.2.0", str(installer), "30", str(files / "update.txt")], cwd=ROOT, check=True)

    class Files(SimpleHTTPRequestHandler):
        def __init__(self, *arguments):
            super().__init__(*arguments, directory=str(files))

        def log_message(self, *_):
            pass

    threading.Thread(target=Server(("127.0.0.1", 18574), Files).serve_forever, daemon=True).start()
    home = benchmark.profile(EXE, [f"http://{HOSTS[n]}:{suspension.PORT}/p/{n}" for n in NAMES])
    data = home / "Knowhere"
    shutil.copytree(data, BENCH / "work")
    (data / "Profiles").mkdir(exist_ok=True)
    shutil.move(BENCH / "work", data / "Profiles" / PROFILE)
    os.environ["LOCALAPPDATA"] = str(home)
    right = []
    try:
        right = [check(what, bool(result)) for what, result in steps(folder, key, home)]
    finally:
        if left := running():
            tree = [left, *left.children(recursive=True)]
            for process in reversed(tree):
                process.kill()
            psutil.wait_procs(tree, 60)
        if registered():
            uninstall("/DELETEDATA=1")
        shutil.rmtree(files, ignore_errors=True)
    now = {k: v for folder in REAL for k, v in listing(folder).items()}
    changed = {k for k in real.keys() | now.keys() if real.get(k) != now.get(k)}
    right.append(check(f"the profile of the user is unchanged, {len(changed)} files differ", not changed))
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
