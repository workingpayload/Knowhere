"""Uses many tabs at random for a long time, then ends the browser in hard ways.

    python tests\\stress.py [--exe PATH] [--tabs 64] [--minutes 15] [--seed 1]

Pages and operation are those of suspension.py, so the mouse and the keyboard
stay free. Tabs in the background are paused after 3 s and unloaded after 9 s.
Needs a debug build and psutil.
"""

import argparse
import collections
import json
import os
import random
import threading
import time
from pathlib import Path

import psutil

import benchmark
import suspension
from benchmark import Browser
from suspension import BODY, EXE, HOSTS, PORT, WEB, Handler, Hands, Server, check, start, stop

NEXT = "<button onclick=\"location.href = '?' + Math.random()\">Do next</button>"


def tabs_saved(home):
    return len(json.loads((home / "Knowhere" / "session.json").read_text())["tabs"])


def runs(name):
    with WEB.lock:
        before = WEB.beats[name]
        return WEB.lock.wait_for(lambda: WEB.beats[name] > before + 1, 15)


class User:
    def __init__(self, browser, hands, names):
        self.browser, self.hands = browser, hands
        self.open, self.closed, self.now = list(names), [], names[0]
        self.did, self.failed = collections.Counter(), []

    def tab(self, name):
        return f"(Page {name}\\b|{HOSTS[name]}(,|$))".replace(".", "\\.")

    def select(self, name):
        self.hands.use("press", "^Tab " + self.tab(name))
        self.now = name

    def step(self):
        kinds = ["select", "next", "reload", "close", "reopen"]
        kind = random.choices(kinds, [60, 20, 5, 8, 7])[0]
        if (kind == "close" and len(self.open) < 10) or (kind == "reopen" and not self.closed):
            kind = "select"
        if kind == "select":
            self.select(random.choice(self.open))
        elif kind == "next":
            self.hands.use("press", "^Do next$")
        elif kind == "reload":
            self.hands.use("press", "^Reload$")
        elif kind == "close":
            name = random.choice([n for n in self.open if n != self.now])
            self.hands.use("press", "^Close " + self.tab(name))
            self.open.remove(name)
            # The browser remembers this many.
            self.closed = [*self.closed, name][-20:]
        else:
            # The menu closes when another window takes the focus.
            for _ in range(5):
                self.hands.use("press", "^Tab menu")
                time.sleep(0.5)
                answer = self.hands.ask("press", "^Reopen closed tab")
                if answer == "yes":
                    break
                self.did["menu was gone"] += 1
            else:
                raise RuntimeError(f"cannot reopen: {answer}")
            self.now = self.closed.pop()
            self.open.append(self.now)
        self.did[kind] += 1
        if not runs(self.now):
            self.failed.append(f"{kind} {self.now}")
            print("no life after", self.failed[-1], self.hands.ask("names", "^[^ ]")[:300])


def sample(browser, user, begin):
    # The browser keeps memory for every element that this client asked about, as
    # long as the client is connected. That is not what is measured here.
    user.hands.close()
    time.sleep(3)
    main = browser.main
    values = (len(user.open), len(browser.tree()), main.memory_info().private / 2**20,
              main.num_handles(), main.num_threads(), browser.memory_mb())
    print(f"{(time.time() - begin) / 60:5.1f} min  {values[0]:3} tabs  {values[1]:3} processes  "
          f"main {values[2]:4.0f} MB  {values[3]:5} handles  {values[4]:3} threads  "
          f"all {values[5]:5.0f} MB", flush=True)
    user.hands = Hands(browser)
    return values


def long_use(exe, names, minutes):
    browser, hands = start(exe, "unload", names, by_hand=True)
    home = benchmark.BENCH / "home"
    user = User(browser, hands, names)
    try:
        user.select(names[0])
        begin = last = time.time()
        samples = [sample(browser, user, begin)]
        while time.time() - begin < minutes * 60:
            user.step()
            if time.time() - last > 60:
                last = time.time()
                samples.append(sample(browser, user, begin))
        print(dict(user.did))
        yield f"every page lives after {user.did.total()} actions", not user.failed
        # After the first third, everything has been used once.
        steady = samples[len(samples) // 3:]
        half = len(steady) // 2
        for what, at, limit in [("memory", 2, 1.15), ("handles", 3, 1.1), ("threads", 4, 1.1)]:
            old, new = (sorted(s[at] for s in part)[len(part) // 2]
                        for part in (steady[:half], steady[half:]))
            yield f"{what} of the main process stay: {old:.0f}, then {new:.0f}", new < old * limit
        tree = browser.tree()
        took = browser.close()
        yield f"ends with code 0 in {took:.0f} ms", True
        _, left = psutil.wait_procs(tree, 10)
        yield "no process is left", not left
        saved = tabs_saved(home)
        yield f"{saved} of {len(user.open)} tabs saved", saved == len(user.open)
    finally:
        if browser.process.poll() is None:
            stop(browser, user.hands)
        else:
            user.hands.close()


def kills(exe):
    home = benchmark.BENCH / "home"
    count = tabs_saved(home)
    for wait in [0, 0.3, 1, 3, 6]:
        browser = Browser(exe, home)
        time.sleep(wait)
        for process in reversed(browser.tree()):
            process.kill()
        psutil.wait_procs([browser.main], 10)
        yield f"killed {wait} s after the window: {tabs_saved(home)} tabs", tabs_saved(home) == count
    WEB.clear()
    browser = Browser(exe, home)
    with WEB.lock:
        yield "starts after it and loads", WEB.lock.wait_for(lambda: WEB.beats, 20)
    browser.close()
    yield "all tabs are there", tabs_saved(home) == count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    parser.add_argument("--tabs", type=int, default=64)
    parser.add_argument("--minutes", type=float, default=15)
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args()
    random.seed(args.seed)
    names = ["shown"] + [f"t{n}" for n in range(1, args.tabs)]
    HOSTS.clear()
    HOSTS.update({name: f"127.0.1.{n + 1}" for n, name in enumerate(names)})
    BODY.clear()
    BODY.update(dict.fromkeys(names, NEXT))
    suspension.NAMES = names
    benchmark.BENCH.mkdir(parents=True, exist_ok=True)
    os.environ["KNOWHERE_TEST_SLEEP"] = f"{suspension.PAUSE},{suspension.UNLOAD}"
    for host in HOSTS.values():
        server = Server((host, PORT), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
    exe = Path(args.exe).resolve()
    right = [check(what, bool(result)) for test in (long_use(exe, names, args.minutes), kills(exe))
             for what, result in test]
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
