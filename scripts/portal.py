"""Stage the public preview independently of local Windows packaging."""
from pathlib import Path
import re
from shutil import copyfile
import subprocess

import brand

OUTPUT = brand.SITE.parent / "dist-portal"
RELEASES = "https://github.com/cristonj/Vibe-DAW/releases"
CONNECT = ("index.html", "config.json", "connect.js", "connect.css", "terms.html", "privacy.html")
PUBLIC = ("studio.png", "mark.svg",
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
        f'<a class="download" href="{RELEASES}">Follow releases '
        '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 13 13 3M4 3h9v9" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg></a>\n'
        '      <div class="detail">Private preview</div>',
        page, flags=re.S)
    if count != 1 or 'href="downloads/' in page:
        raise ValueError("Unexpected download markup")
    page = page.replace("Download Vibe, a free open-source desktop DAW.",
                        "Explore Vibe, a music studio for Windows in private preview.")
    allowed = {"index.html", *PUBLIC, *brand.COMPONENTS}
    allowed.update(f"connect/{asset}" for asset in CONNECT)
    if output.exists():
        extras = [p for p in output.rglob("*") if p.is_file() and p.relative_to(output).as_posix() not in allowed]
        if extras:
            raise ValueError(f"Unexpected file in public directory: {extras[0]}")
    for asset in (*PUBLIC, *brand.COMPONENTS):
        target = output / asset
        target.parent.mkdir(parents=True, exist_ok=True)
        copyfile(site / asset, target)
    subprocess.run(["node", Path(__file__).with_name("connect.mjs"), output.resolve()], check=True)
    (output / "index.html").write_bytes(page.encode("utf-8"))
    print(f"Public preview ready in {output} · {len(allowed)} files")


if __name__ == "__main__":
    stage()
