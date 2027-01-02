"""Checks that the built-in scriptlets remove the ads of a video player.

    python tests\\player_ads.py [--exe PATH]

The page is local and behaves like the player of YouTube. One host has the
rules, the other has none. Nothing is sent to YouTube. Needs psutil.
"""

import argparse
import json
import re
import threading
from pathlib import Path
from urllib.parse import unquote

import benchmark
import suspension
from benchmark import BENCH, EXE, ROOT, Browser, Server
from security import waits
from suspension import Hands, check, stop

PORT = 18601
RULED, PLAIN = "127.0.0.50", "127.0.0.51"
PAGE = """<!doctype html><title>Player</title><script>
var ytInitialPlayerResponse = { video: 'kept', adPlacements: [1], adSlots: [2], playerAds: [3] };
</script><div id=player class=ad-showing><video muted></video></div><script>
// Twenty seconds of silence.
const sound = () => {
    const head = new DataView(new ArrayBuffer(44)), size = 160000;
    const text = (at, s) => [...s].forEach((c, i) => head.setUint8(at + i, c.charCodeAt()));
    text(0, 'RIFF'); head.setUint32(4, 36 + size, true); text(8, 'WAVEfmt ');
    head.setUint32(16, 16, true); head.setUint16(20, 1, true); head.setUint16(22, 1, true);
    head.setUint32(24, 8000, true); head.setUint32(28, 8000, true);
    head.setUint16(32, 1, true); head.setUint16(34, 8, true);
    text(36, 'data'); head.setUint32(40, size, true);
    return URL.createObjectURL(new Blob([head, new Uint8Array(size).fill(128)], { type: 'audio/wav' }));
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
(async () => {
    const video = document.querySelector('video'), out = {};
    out.data = Object.keys(ytInitialPlayerResponse).filter((k) => ytInitialPlayerResponse[k]).join();
    video.src = sound();
    await video.play();
    await wait(2000);
    out.ended = video.ended;
    out.hidden = video.style.opacity === '0';
    player.className = '';
    video.src = sound();
    await video.play();
    await wait(1500);
    out.plays = video.currentTime > 0.5 && video.currentTime < 5;
    out.visible = video.style.opacity === '';
    fetch('/done?' + encodeURIComponent(JSON.stringify(out)));
})();
</script>"""
SEEN = {}


class Handler(suspension.Handler):
    def do_GET(self):
        path, _, query = self.path.partition("?")
        if path == "/done":
            SEEN[self.headers["Host"].split(":")[0]] = json.loads(unquote(query))
        self.reply(PAGE.encode() if path == "/watch" else b"")


def rules():
    """The rules of the browser, for the host of the test."""
    source = (ROOT / "crates/browser-privacy/src/scriptlets.rs").read_text(encoding="utf-8")
    text = re.search(r'BUILT_IN: &str = "\\\n(.*?)";', source, re.S)[1]
    return re.sub(r"^[^#]+", RULED, text, flags=re.M)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=EXE)
    exe = Path(parser.parse_args().exe).resolve()
    BENCH.mkdir(parents=True, exist_ok=True)
    for host in (RULED, PLAIN):
        threading.Thread(target=Server((host, PORT), Handler).serve_forever, daemon=True).start()
    urls = [f"http://{host}:{PORT}/watch" for host in (RULED, PLAIN)]
    home = benchmark.profile(exe, urls)
    custom = home / "Knowhere" / "Filters" / "custom.txt"
    custom.write_text(custom.read_text() + rules())
    browser = Browser(exe, home)
    hands = Hands(browser)
    try:
        # Chromium does not start videos in the background.
        waits(lambda: RULED in SEEN, 30)
        hands.use("press", "^Tab " + PLAIN.replace(".", "\\.") + "$")
        waits(lambda: PLAIN in SEEN, 30)
    finally:
        stop(browser, hands)
    ruled, plain = SEEN.get(RULED, {}), SEEN.get(PLAIN, {})
    right = [
        check("ads are cut out of the first page", ruled.get("data") == "video"),
        check("an ad ends at once", ruled.get("ended") is True),
        check("and is not shown", ruled.get("hidden") is True),
        check("the video after it plays from its start", ruled.get("plays") is True),
        check("and is shown", ruled.get("visible") is True),
        check("a page without rules keeps its data",
              plain.get("data") == "video,adPlacements,adSlots,playerAds"),
        check("and its ad", plain.get("ended") is False and plain.get("hidden") is False),
    ]
    if not all(right):
        print(SEEN)
    print(f"{sum(right)} of {len(right)} right")
    raise SystemExit(not all(right))


if __name__ == "__main__":
    main()
