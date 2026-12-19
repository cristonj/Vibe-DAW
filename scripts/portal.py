"""Stage the public preview independently of local Windows packaging."""
from pathlib import Path
import re
from shutil import copyfile
import subprocess

import brand

OUTPUT = brand.SITE.parent / "dist-portal"
RELEASES = "https://github.com/cristonj/Vibe-DAW/releases"
PUBLIC = ("studio.png", "lyrics.png", "piano.png", "wordmark.svg", "mark.svg",
          "style.css", "sw.js", "brand/wordmark.js", "brand/wordmark.css",
          "project-footer.css")


def stage(site=brand.SITE, output=OUTPUT):
    subprocess.run(["node", Path(__file__).with_name("footer.mjs"), "--check", site], check=True)
    page = (site / "index.html").read_text(encoding="utf-8")
    if brand.hero(site) not in page:
        raise ValueError("Run python scripts/brand.py to refresh the hero first")
    # Only release publicly approved artifacts. Local installers never enter the hosting tree.
    page, count = re.subn(
        r'<a class="download" .*?</a>\s*<div class="detail">.*?</div>',
        f'<a class="download" href="{RELEASES}">Follow Windows releases ↗</a>\n'
        '      <div class="detail">Private preview <b>·</b> Public download coming soon</div>',
        page, flags=re.S)
    if count != 1 or 'href="downloads/' in page:
        raise ValueError("Unexpected download markup")
    page = page.replace("Download Vibe, a free open-source desktop DAW.",
                        "Explore Vibe, a music studio for Windows in private preview.")
    page = page.replace("Run the installer, open Vibe from Start and press Space to play the demo.",
                        "Preview users can open Vibe from Start and press Space to play the demo.")
    allowed = {"index.html", *PUBLIC, *brand.COMPONENTS}
    if output.exists():
        extras = [p for p in output.rglob("*") if p.is_file() and p.relative_to(output).as_posix() not in allowed]
        if extras:
            raise ValueError(f"Unexpected file in public directory: {extras[0]}")
    for asset in (*PUBLIC, *brand.COMPONENTS):
        target = output / asset
        target.parent.mkdir(parents=True, exist_ok=True)
        copyfile(site / asset, target)
    (output / "index.html").write_bytes(page.encode("utf-8"))
    print(f"Public preview ready in {output} · {len(allowed)} files")


if __name__ == "__main__":
    stage()
