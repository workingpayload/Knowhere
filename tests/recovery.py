"""Checks hung pages, killed processes and the list of resources.

    python tests\\recovery.py [--exe PATH] [--only TEXT]

Pages and operation are those of suspension.py, so the mouse and the keyboard
stay free. Needs psutil.
"""

import argparse
import os
import threading
import time
from pathlib import Path

import suspension
from suspension import BODY, EXE, HOSTS, PORT, WEB, Handler, Server, beats, check, select, start, stop

suspension.NAMES = NAMES = ["shown", "plain", "other", "leave", "hang", "forever", "alert", "print"]
HOSTS.clear()
HOSTS.update({name: f"127.0.0.{n + 1}" for n, name in enumerate(NAMES)})
# Work that starts on its own time, so that the press itself is over.
LATER = "<button onclick=\"go(); setTimeout(() => {{ {} }}, 300)\">Do {}</button>"
BODY.update({
    # The rules of the profile block this folder and this class on 127.0.0.1.
    "shown": """<p class=adbox>Advertisement</p><script>
        fetch('/ad/x').then(() => fetch('/done?leak'), () => fetch('/done?blocked'));
        setInterval(() => { if (!document.querySelector('.adbox').offsetHeight)
            fetch('/done?hidden'); }, 500);</script>""",
    "hang": LATER.format("for (const t = Date.now(); Date.now() - t < 28000;);", "hang"),
    "forever": LATER.format("for (;;);", "forever"),
    "alert": LATER.format("alert('Text of the page'); fetch('/done?closed')", "alert"),
    "print": LATER.format("print(); fetch('/done?printed')", "print"),
})
HANGS = "does not answer"
CRASHED = "stopped working"


def notice(hands, text, seconds):
    """Seconds until a notice with this text is there, or None."""
    begin = time.time()
    while time.time() - begin < seconds:
        if text in hands.ask("names", text):
            after = time.time() - begin
            time.sleep(0.6)  # Presses right after a notice appears are ignored.
            return after
        time.sleep(0.5)
    return None


def gone(hands, text, seconds):
    begin = time.time()
    while time.time() - begin < seconds:
        if text not in hands.ask("names", text):
            return True
        time.sleep(0.5)
    return False


def kill(browser, kind):
    found = [p for p in browser.tree()[1:] if any(kind in part for part in p.cmdline())]
    for process in found:
        process.kill()
    return len(found)


def loaded(name, action):
    before = WEB.loads[name]
    action()
    try:
        WEB.wait(lambda: WEB.loads[name] > before, name)
    except TimeoutError:
        return False
    return True


def hangs(browser, hands):
    yield "a working page has no notice", notice(hands, HANGS, 20) is None
    select(hands, "hang")
    hands.use("press", "^Do hang$")
    after = notice(hands, HANGS, 27)
    yield f"notice about the hung page after {after and round(after)} s", after is not None
    yield "it goes away when the page answers", gone(hands, HANGS, 25)

    select(hands, "forever")
    hands.use("press", "^Do forever$")
    after = notice(hands, HANGS, 40)
    yield f"notice about the endless page after {after and round(after)} s", after is not None
    select(hands, "plain")
    yield "another tab works meanwhile", beats(2)["plain"] > 0
    select(hands, "forever")
    yield "the notice is still there", notice(hands, HANGS, 40) is not None
    hands.use("press", "^Stop the page")
    yield "stopped", notice(hands, CRASHED, 10) is not None
    yield "reloaded", loaded("forever", lambda: hands.use("press", "^Reload\\. "))
    yield "no notice after it", gone(hands, CRASHED, 5)


def dialogs(browser, hands):
    select(hands, "alert")
    hands.use("press", "^Do alert$")
    yield "an open alert() is not a hang", notice(hands, HANGS, 30) is None
    hands.use("press", "^OK$")
    WEB.wait(lambda: "closed" in WEB.done, "alert closed")
    yield "the page goes on", beats(2)["alert"] > 0
    select(hands, "print")
    hands.use("press", "^Do print$")
    yield "an open print window is not a hang", notice(hands, HANGS, 30) is None


def crashes(browser, hands):
    WEB.wait(lambda: {"blocked", "hidden"} <= WEB.done, "rules")
    yield "rules work before", "leak" not in WEB.done
    print(f"killing {kill(browser, 'type=renderer')} page processes")
    yield "notice about the crash", notice(hands, CRASHED, 10) is not None
    WEB.done.clear()
    yield "reloaded", loaded("shown", lambda: hands.use("press", "^Reload\\. "))
    WEB.wait(lambda: {"blocked", "hidden"} <= WEB.done, "rules after the crash")
    yield "rules work after", "leak" not in WEB.done
    select(hands, "plain")
    yield "a tab in the background tells it too", notice(hands, CRASHED, 10) is not None
    yield "and reloads", loaded("plain", lambda: hands.use("press", "^Reload\\. "))
    for kind in ["type=gpu-process", "network.mojom.NetworkService", "storage.mojom.StorageService"]:
        count = kill(browser, kind)
        time.sleep(3)
        yield f"pages work after killing {count} {kind}", count > 0 and beats(2)["plain"] > 0
    yield "new pages load", loaded("plain", lambda: hands.use("press", "^Reload$"))


def resources(browser, hands):
    def lines(name):
        return [t for t in hands.ask("names", f"^Page {name}\\b.* \\u2014 ").split("|") if t]

    select(hands, "shown")
    hands.use("press", "^Menu$")
    hands.use("press", "^Memory and processor use")
    time.sleep(6)
    print("\n".join(hands.ask("names", " \\u2014 .*processor").split("|")))
    yield "memory of a tab", any(" MB, processor" in line for line in lines("plain"))
    yield "memory of the browser", " MB" in hands.ask("names", "^Browser ")
    hands.use("press", "^Unload: Page plain")
    time.sleep(3)
    yield "unloaded", any("not loaded" in line for line in lines("plain"))
    hands.use("press", "Unload the other tabs$")
    time.sleep(3)
    yield "the others too", any("not loaded" in line for line in lines("other"))
    yield "but not a page that wants to stay", not any("not loaded" in t for t in lines("leave"))
    count = beats(2)
    yield "only what is kept runs", count["other"] == 0 and count["leave"] > 0
    hands.use("press", "^Close this list$")
    yield "loaded again when selected", loaded("plain", lambda: select(hands, "plain"))


GROUPS = {
    "hangs": (hangs, ["shown", "plain", "hang", "forever"]),
    "dialogs": (dialogs, ["shown", "alert", "print"]),
    "crashes": (crashes, ["shown", "plain"]),
    "resources": (resources, ["shown", "plain", "other", "leave"]),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    parser.add_argument("--only", choices=GROUPS)
    args = parser.parse_args()
    suspension.BENCH.mkdir(parents=True, exist_ok=True)
    os.environ.pop("KNOWHERE_TEST_SLEEP", None)
    for host in HOSTS.values():
        server = Server((host, PORT), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
    right = []
    for group, (test, names) in GROUPS.items():
        if args.only not in (None, group):
            continue
        print(f"--- {group}")
        browser, hands = start(Path(args.exe).resolve(), "pause", names, by_hand=group != "resources")
        try:
            right += [check(what, bool(result)) for what, result in test(browser, hands)]
        finally:
            stop(browser, hands)
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
