"""Fetches the compiler, Windows SDK and CMake that a release is built with.

    python packaging\\tools.py

Prints their folder. tools.json lists the official downloads. The Visual Studio
of another computer would make another program from the same source.
"""

import hashlib
import http.client
import io
import json
import shutil
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST = ROOT / "packaging" / "tools.json"
FOLDER = ROOT / "target" / "tools"


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "knowhere-release"})
    for wait in (5, 20, None):
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                return answer.read()
        except (OSError, http.client.HTTPException):
            if wait is None:
                raise
            time.sleep(wait)


def unpack(archive, take, folder):
    for name in archive.namelist():
        for start, place in take.items():
            if name.startswith(start) and not name.endswith("/"):
                target = folder / place / name[len(start):]
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(archive.read(name))


def main():
    text = LIST.read_bytes()
    done = FOLDER / hashlib.sha256(text).hexdigest()[:12]
    if not done.exists():
        new = FOLDER / "new"
        if new.exists():
            shutil.rmtree(new)
        for entry in json.loads(text):
            print(f"Fetching {entry['name']}", file=sys.stderr)
            data = fetch(entry["url"])
            if hashlib.sha256(data).hexdigest() != entry["sha256"]:
                raise SystemExit(f"Not the expected file: {entry['url']}")
            unpack(zipfile.ZipFile(io.BytesIO(data)), entry["take"], new)
        # Only a complete set gets the final name.
        new.rename(done)
    print(done)


if __name__ == "__main__":
    main()
