"""Writes the licence notices and the list of everything in the browser.

    python inventory.py STAGE CEF_FOLDER BOM_FILE

Only what ends up in the program is listed, not the tools that build it.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
STARTS = ("LICEN", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT")
MIT = """Copyright (c) {}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def run(*command):
    return subprocess.run(command, cwd=ROOT, check=True, capture_output=True, encoding="utf-8").stdout


def packages():
    data = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET))
    known = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    waiting = [i for i, p in known.items() if p["name"] == "browser-app"]
    found = {}
    while waiting:
        package = waiting.pop()
        if package not in found:
            found[package] = known[package]
            waiting += [d["pkg"] for d in nodes[package]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((p for p in found.values()), key=lambda p: (p["name"], p["version"]))


def texts(package):
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(STARTS))
    if files:
        return [f.read_text("utf-8", "replace").strip() for f in files]
    choices = package["license"] or ""
    if "MIT" in choices:
        return [MIT.format(", ".join(package["authors"]) or f"the authors of {package['name']}")]
    if "Apache-2.0" in choices or "MPL-2.0" in choices:
        return ["The text of the licence is at the end of this file."]
    raise SystemExit(f"No licence text for {package['name']}")


def main():
    stage, cef, bom = map(Path, sys.argv[1:])
    version = json.loads((cef / "archive.json").read_text())["name"].split("_")[2]
    ours = [p for p in packages() if p["source"] is None]
    others = [p for p in packages() if p["source"]]
    assert ours and all(p["license"] == "MPL-2.0" for p in ours)

    parts = [
        "Knowhere contains the work of many others. Thank you.\n\n"
        "Chromium and what it contains: CHROMIUM-CREDITS.html\n"
        "The Rust standard library: RUST-COPYRIGHT.html\n"
        "Chromium Embedded Framework and Rust packages: below\n\n"
        "The source code of each Rust package, unchanged, is at the address next to it."
    ]
    header = (cef / "include" / "cef_app.h").read_text("utf-8")
    comment = header.split("// ----")[0]
    notice = "\n".join(line.removeprefix("//").strip() for line in comment.splitlines()).strip()
    assert notice.startswith("Copyright (c)") and notice.endswith("DAMAGE.")
    parts.append(f"Chromium Embedded Framework {version}\nhttps://github.com/chromiumembedded/cef\n\n{notice}")
    for p in others:
        address = f"https://crates.io/crates/{p['name']}/{p['version']}"
        parts.append("\n\n".join([f"{p['name']} {p['version']}\nLicence: {p['license']}\n{address}", *texts(p)]))
    system = Path(run("rustc", "--print", "sysroot").strip()) / "share" / "doc"
    for name, file in [("Apache License 2.0", system / "cargo" / "LICENSE-APACHE"),
                       ("Mozilla Public License 2.0", ROOT / "LICENSE")]:
        parts.append(f"{name}\n\n{file.read_text('utf-8').strip()}")
    line = "\n\n" + "=" * 78 + "\n\n"
    text = re.sub(r"\r\n?", "\n", line.join(parts)) + "\n"
    (stage / "THIRD-PARTY-NOTICES.txt").write_text(text, "utf-8", newline="\r\n")
    (stage / "RUST-COPYRIGHT.html").write_bytes((system / "rust" / "COPYRIGHT-library.html").read_bytes())

    lock = (ROOT / "Cargo.lock").read_text("utf-8")
    sums = {(n, v): c for n, v, c in re.findall(
        r'name = "(.+)"\nversion = "(.+)"\nsource = .+\nchecksum = "(.+)"', lock.replace("\r\n", "\n"))}
    app = next(p for p in ours if p["name"] == "browser-app")
    engine = version.split("+")[0]
    chromium = version.split("chromium-")[1]
    components = [
        {"type": "framework", "name": "cef", "version": version,
         "purl": f"pkg:github/chromiumembedded/cef@{engine}", "licenses": [{"license": {"id": "BSD-3-Clause"}}]},
        {"type": "framework", "name": "chromium", "version": chromium,
         "cpe": f"cpe:2.3:a:google:chrome:{chromium}:*:*:*:*:*:*:*"},
    ] + [
        {"type": "library", "name": p["name"], "version": p["version"],
         "purl": f"pkg:cargo/{p['name']}@{p['version']}",
         "hashes": [{"alg": "SHA-256", "content": sums[p["name"], p["version"]]}],
         "licenses": [{"expression": p["license"].replace("/", " OR ")}]}
        for p in others
    ]
    document = {
        "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
        "metadata": {"component": {"type": "application", "name": "Knowhere", "version": app["version"],
                                   "licenses": [{"license": {"id": "MPL-2.0"}}]}},
        "components": components,
    }
    bom.write_text(json.dumps(document, indent=2) + "\n", "utf-8", newline="\n")
    print(f"{len(others)} packages, CEF {engine}, Chromium {chromium}")


main()
