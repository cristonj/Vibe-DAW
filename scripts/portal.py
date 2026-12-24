"""Stage only website assets. The desktop packages live on GitHub Releases."""
from pathlib import Path
import re
from shutil import copyfile
import subprocess

import brand

OUTPUT = brand.SITE.parent / "dist-portal"
RELEASES = "https://github.com/cristonj/Vibe-DAW/releases"
VERSION = "0.11.1"
PACKAGE_ROOT = f"{RELEASES}/download/v{VERSION}/"
PACKAGES = ("Vibe-Windows-x64.msi", "Vibe-Windows-x64.exe",
            "Vibe-macOS-universal.dmg", "Vibe-Linux-x64.deb", "Vibe-Linux-arm64.deb",
            "Vibe-Linux-x64.tar.gz", "Vibe-Linux-arm64.tar.gz", "SHA256SUMS.txt")
CONNECT = ("index.html", "config.json", "connect.js", "connect.css", "terms.html", "privacy.html")
# Captures of the app that the landing page moves through.
TOUR = """
accepted audio automation clip-both clip-first clip-theirs clip-yours compare conflict drums
effects export history live lyrics merged mixer prompter providers record roll sampler score
suggest take usage words working
""".split()
PUBLIC = (*(f"tour/{name}.webp" for name in TOUR),
          "phone-arrange.webp", "phone-prompter.webp", "phone-thread.webp",
          "mark.svg", "icon-192.png", "og.png",
          "style.css", "sw.js", "downloads.js", "landing.js", "brand/wordmark.js", "brand/wordmark.css",
          "project-footer.css", "fonts/inter.woff2")


def validate_downloads(page):
    links = re.findall(r'(?:href|src)="([^"]+)"', page)
    binaries = [link for link in links if link.endswith((".dmg", ".deb", ".tar.gz", ".msi", ".exe", "SHA256SUMS.txt"))]
    if sorted(binaries) != sorted(PACKAGE_ROOT + name for name in PACKAGES):
        raise ValueError("Desktop downloads must link directly to the matching GitHub release")
    if f"{RELEASES}/tag/v{VERSION}" not in links or any(url.lstrip("/").startswith("downloads/") for url in links):
        raise ValueError("Unexpected release or local download link")


def stage(site=brand.SITE, output=OUTPUT):
    subprocess.run(["node", Path(__file__).with_name("footer.mjs"), "--check", site], check=True)
    page = (site / "index.html").read_text(encoding="utf-8")
    if brand.hero(site) not in page or brand.closing(site) not in page:
        raise ValueError("Run python scripts/brand.py to refresh the wordmarks first")
    validate_downloads(page)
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
    print(f"Download portal ready in {output} · {len(allowed)} files")


if __name__ == "__main__":
    stage()
