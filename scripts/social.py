"""Refresh site/og.png from the landing page's own wordmark, font and studio picture.

Needs Pillow and Chrome. Set CHROME when it isn't in the usual Windows folder.
"""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
from shutil import copytree
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread

from PIL import Image

import brand

CHROME = os.environ.get("CHROME", "C:/Program Files/Google/Chrome/Application/chrome.exe")
STYLE = """
html, body {width:1200px; height:630px; overflow:hidden; background:#090909; min-height:0}
* {animation:none!important}
.vibe-layered {position:absolute!important; left:70px; top:128px; width:452px!important; z-index:2}
.app {position:absolute; left:590px; top:36px; width:920px; height:474px; border-radius:14px; overflow:hidden;
  box-shadow:0 0 0 1px #ffffff2e, 0 0 0 10px #ffffff08, 0 30px 90px #000}
.app img {width:920px}
.app::after {content:""; position:absolute; inset:0; background:linear-gradient(#0000 50%, #090909e0 78%, #090909f0)}
h1 {position:absolute; margin:0; left:0; width:1200px; top:392px; z-index:3; text-align:center; font-size:64px;
  font-weight:750; line-height:1.2; letter-spacing:-.03em; text-shadow:0 2px 14px #000c, 0 0 44px #000}
"""


class Quiet(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


if __name__ == "__main__":
    with TemporaryDirectory(ignore_cleanup_errors=True) as name:
        folder = Path(name)
        copytree(brand.SITE, folder / "site")
        (folder / "site/social.html").write_text(
            '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css">'
            f'<link rel="stylesheet" href="brand/wordmark.css"><style>{STYLE}</style>{brand.hero(brand.SITE)}'
            '<div class="app"><img src="studio.webp"></div><h1>The open-source agentic DAW</h1>', encoding="utf-8")
        server = ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=folder / "site"))
        Thread(target=server.serve_forever, daemon=True).start()
        shot = folder / "social.png"
        subprocess.run([CHROME, "--headless=new", f"--user-data-dir={folder / 'profile'}", "--window-size=1200,630",
                        "--force-device-scale-factor=2", "--hide-scrollbars", "--virtual-time-budget=5000",
                        f"--screenshot={shot}", f"http://127.0.0.1:{server.server_port}/social.html"],
                       capture_output=True, timeout=90, check=True)
        server.shutdown()
        with Image.open(shot) as image:
            image.convert("RGB").resize((1200, 630), Image.Resampling.LANCZOS).save(brand.SITE / "og.png", optimize=True)
