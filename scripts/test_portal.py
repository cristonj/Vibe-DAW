from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
import re

from PIL import Image

import brand
import portal
import tour


class PublicPortal(TestCase):
    def test_rejects_proxy_urls_mixed_versions_and_missing_packages(self):
        page = (brand.SITE / "index.html").read_text(encoding="utf-8")
        for base in ("/downloads/", "https://vibedaw.org/assets/", portal.RELEASES + "/download/v0.0.1/", ""):
            with self.subTest(base=base), self.assertRaises(ValueError):
                portal.validate_downloads(page.replace(portal.PACKAGE_ROOT, base, 1))
        with self.assertRaises(ValueError):
            portal.validate_downloads(page.replace(portal.PACKAGES[0], portal.PACKAGES[1]))

    def test_portal_only_links_to_release_assets(self):
        with TemporaryDirectory() as temp:
            out = Path(temp)
            portal.stage(output=out)
            html = (out / "index.html").read_text(encoding="utf-8")
            self.assertIn(portal.RELEASES, html)
            self.assertNotIn("Private preview", html)
            self.assertIn("downloads.js", html)
            links = re.findall(r'href="([^"]+)"', html)
            for name in portal.PACKAGES:
                self.assertEqual(links.count(portal.PACKAGE_ROOT + name), 1)
            downloads = re.findall(r'<a\b(?=[^>]*\sdownload(?:[\s=>]))[^>]*>', html)
            self.assertEqual(downloads, [])
            self.assertNotRegex(html, r"<audio|#listen|listen[.]js|last-light|sketch[.]mp3")
            self.assertFalse(any(p.suffix in {".mp3", ".vibe", ".mid"} for p in out.rglob("*")))
            self.assertFalse(any(p.name.endswith((".dmg", ".deb", ".tar.gz", ".msi", ".exe", ".zip"))
                                 for p in out.rglob("*")))
            self.assertEqual(html.count('class="download"'), 1)
            self.assertIn('<a class="detail" href="https://github.com/cristonj/VibeDAW">GitHub', html)
            self.assertIn('class="release-info"', html.split('</details>')[0])
            self.assertNotIn('class="score"', html)
            self.assertIn('href="https://github.com/cristonj/mvc"', html)
            self.assertIn('<h1>The open-source agentic DAW</h1>', html)
            self.assertIn('id="moving-from-web"', html)
            self.assertIn('#moving-from-the-web-edition', html)
            self.assertNotIn("downloads/", html)
            self.assertNotRegex(html, r'<style|\sstyle=|\son\w+=|<script(?![^>]*\ssrc=)')
            self.assertIn('<link rel="stylesheet" href="project-footer.css">', html)
            footer = html.split("<footer>")[1].split("</footer>")[0]
            self.assertEqual(re.findall(r'data-project="([^"]+)"', footer),
                             ["vibe", "mtw", "chatrpe", "lacuna"])
            self.assertIn('href="#top" aria-label="Vibe DAW"', footer)
            self.assertIn('id="top"', html)
            for label in ("All releases", "Privacy &amp; terms", "MIT license", "Shared Icons", "Support"):
                self.assertIn(f">{label}</a>", footer)
            self.assertNotIn("<script", footer)
            for link in re.findall(r'\s(?:href|src)="([^"]+)"', html):
                if not link.startswith(("https://", "mailto:", "/", "#")):
                    self.assertTrue((out / link).is_file(), link)
            self.assertEqual({f.name for f in (out / "connect").iterdir()}, set(portal.CONNECT))
            connection = (out / "connect" / "index.html").read_text(encoding="utf-8")
            self.assertIn('aria-describedby="desktop-notice"', connection)
            self.assertIn("without uploading local files", connection)
            self.assertIn("Save to cloud", connection)
            self.assertIn("sync edits and audio automatically", connection)
            self.assertIn("Remember this computer", connection)
            self.assertNotRegex(connection, r"<input[^>]*\schecked")
            self.assertIn('href="mailto:jacksoncris44@gmail.com?subject=Delete%20my%20Vibe%20account"', connection)
            self.assertNotIn("connect.js", html)
            self.assertNotIn("firebase", html.lower())
            self.assertNotIn("AIza", (out / "connect" / "connect.js").read_text(encoding="utf-8"))
            (out / "should-not-ship.exe").write_bytes(b"")
            with self.assertRaises(ValueError):
                portal.stage(output=out)


class PortalTest(TestCase):
    def test_wordmarks_match_components_and_content_security_policy(self):
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        self.assertIn(brand.hero(brand.SITE), html)
        self.assertIn(brand.closing(brand.SITE), html.split('<section class="closing">')[1])
        # default-src 'self' blocks inline styles and scripts.
        self.assertNotRegex(html, r"<style|\sstyle=|\son\w+=|<script(?![^>]*\ssrc=)")
        ids = re.findall(r'\sid="([^"]+)"', html)
        self.assertEqual(len(ids), len(set(ids)))
        self.assertLessEqual(set(re.findall(r"url\(#([^)]+)\)", html)), set(ids))

    def test_text_can_be_selected_and_blocked_storage_is_harmless(self):
        css = (brand.SITE / "style.css").read_text(encoding="utf-8")
        for selector in re.findall(r"([^{}]+){[^{}]*user-select:none", css):
            for part in selector.split(","):
                self.assertIn(part.strip(), {"button", "summary", ".ink-letter"})
        script = (brand.SITE / "landing.js").read_text(encoding="utf-8")
        for access in re.finditer(r"localStorage", script):
            self.assertIn("try {", script[max(0, access.start() - 80):access.start()])

    def test_every_picture_in_a_tour_has_a_part_to_frame_and_a_caption(self):
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        css = (brand.SITE / "style.css").read_text(encoding="utf-8")
        figures = re.findall(r'<figure class="([^"]+)">(.*?)</figure>', html, re.S)
        self.assertGreater(len(figures), 15)
        for name, _ in figures:
            with self.subTest(figure=name):
                self.assertRegex(css, rf"[.]{name.split()[0]}\b[^{{}}]*{{--")
        rows = re.findall(r"<li>(.*?)</li>", html, re.S)
        for row in rows:
            self.assertRegex(row, r"<h3>.+</h3><p>.+</p>")
            self.assertIn("<figure", row)
        captioned = [name for name, body in figures if "<figcaption>" in body]
        self.assertEqual(len(captioned) + sum(row.count("<figure") for row in rows), len(figures))

    def test_local_files_are_checked_and_images_keep_their_shape(self):
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        links = re.findall(r'\s(?:href|src)="([^"]+)"', html)
        # A list of sizes holds a file and its width for each one.
        sizes = [part.split() for value in re.findall(r'\ssrcset="([^"]+)"', html) for part in value.split(", ")]
        local = {url for url in links + [name for name, _ in sizes] if not url.startswith(("https://", "mailto:", "/", "#"))}
        # The social preview is linked by absolute URL in the page metadata.
        self.assertEqual(local, set(portal.PUBLIC) - {"sw.js", "og.png"})
        self.assertIn('content="https://vibedaw.org/og.png"', html)
        with Image.open(brand.SITE / "og.png") as preview:
            self.assertEqual(preview.size, (1200, 630))
        for name, width in sizes:
            with self.subTest(name=name), Image.open(brand.SITE / name) as image:
                self.assertEqual(width, f"{image.width}w")
        images = re.findall(r'<(?:img|source)\b[^>]*>', html)
        for tag in images:
            name = re.findall(r'[ "]([^ "]+[.]webp)', tag)[-1]
            with self.subTest(name=name), Image.open(brand.SITE / name) as image:
                self.assertEqual(image.format, "WEBP")
                self.assertIn(f'width="{image.width}" height="{image.height}"', tag)

    def test_tour_pictures_match_the_part_each_figure_frames(self):
        css = (brand.SITE / "style.css").read_text(encoding="utf-8")
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        for name in tour.NAMES:
            self.assertIn(f'<img src="tour/{name}-', html)
        self.assertEqual(tour.retag(html, css), html, "Run python scripts/tour.py")
        self.assertEqual({p.name for p in (brand.SITE / "tour").iterdir()}, set(tour.files(css)))


if __name__ == "__main__":
    main()
