"""Tells whether the engine in Cargo.lock still gets security fixes.

    python packaging\\engine.py

Ends with 1 if there is something to do. engine.json lists the branches with
long support and its last day, from the CEF wiki page "BranchesAndBuilding".
"""

import json
import re
import urllib.request
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "knowhere-engine-check"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read().decode()


def numbers(version):
    return tuple(int(n) for n in re.findall(r"\d+", version.split("+")[0]))


def judge(pinned, builds, crates, support, today):
    """What is wrong. All versions are those of CEF."""
    branch = numbers(pinned)[0]
    problems = []
    if support.get(str(branch), "") < today:
        problems.append(f"CEF {branch} gets no fixes any more, or engine.json has no date for it.")
    same = max((b for b in builds if numbers(b)[0] == branch), key=numbers, default=pinned)
    if numbers(same) > numbers(pinned):
        problems.append(f"CEF {same} is available for this branch.")
    if problems:
        for name, end in sorted(support.items(), key=lambda entry: int(entry[0])):
            if end >= today:
                build = max((b for b in builds if numbers(b)[0] == int(name)), key=numbers, default="none")
                crate = max((c for c in crates if numbers(c)[0] == int(name)), key=numbers, default="none")
                problems.append(f"  {name}: fixes until {end}, stable build {build}, cef crate for {crate}")
    return problems


def main():
    lock = (ROOT / "Cargo.lock").read_text("utf-8")
    pinned = re.search(r'name = "cef"\r?\nversion = "[^"+]+\+([^"]+)"', lock).group(1)
    index = json.loads(fetch("https://cef-builds.spotifycdn.com/index.json"))
    builds = [v["cef_version"].split("+")[0] for v in index["windows64"]["versions"] if v["channel"] == "stable"]
    entries = [json.loads(line) for line in fetch("https://index.crates.io/3/c/cef").splitlines()]
    crates = [e["vers"].split("+")[1] for e in entries if not e["yanked"] and "+" in e["vers"]]
    support = json.loads((ROOT / "packaging" / "engine.json").read_text())
    problems = judge(pinned, builds, crates, support, date.today().isoformat())
    print(f"In use: CEF {pinned}")
    print("\n".join(problems) or "Nothing to do.")
    raise SystemExit(bool(problems))


if __name__ == "__main__":
    main()
