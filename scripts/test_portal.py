from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
import re

import brand
import portal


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
            self.assertEqual(downloads, ['<a href="last-light.vibe" download>', '<a href="last-light.mid" download>'])
            self.assertEqual(re.findall(r'<audio preload="none" src="([^"]+)"></audio>', html),
                             ["sketch.mp3", "last-light.mp3"])
            self.assertNotIn("autoplay", html)
            self.assertFalse(any(p.name.endswith((".dmg", ".deb", ".tar.gz", ".msi", ".exe", ".zip"))
                                 for p in out.rglob("*")))
            self.assertEqual(html.count('class="download"'), 1)
            self.assertIn('<a class="detail" href="https://github.com/cristonj">GitHub', html)
            self.assertIn('class="release-info"', html.split('</details>')[0])
            self.assertNotIn('class="score"', html)
            self.assertEqual(html.count('<img '), 3)
            self.assertIn('class="cover" src="last-light.svg"', html)
            self.assertEqual(re.findall(r'<a href="([a-z]+[.]png)"', html),
                             ["drums.png", "piano.png", "automation.png", "lyrics.png"])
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
            self.assertIn('href="mailto:jacksoncris44@gmail.com?subject=Delete%20my%20Vibe%20account"', connection)
            self.assertNotIn("connect.js", html)
            self.assertNotIn("firebase", html.lower())
            self.assertNotIn("AIza", (out / "connect" / "connect.js").read_text(encoding="utf-8"))
            (out / "should-not-ship.exe").write_bytes(b"")
            with self.assertRaises(ValueError):
                portal.stage(output=out)


class PortalTest(TestCase):
    def test_hero_matches_components_and_content_security_policy(self):
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        self.assertIn(brand.hero(brand.SITE), html)
        # default-src 'self' blocks inline styles and scripts.
        self.assertNotRegex(html, r"<style|\sstyle=|\son\w+=|<script(?![^>]*\ssrc=)")
        ids = re.findall(r'\sid="([^"]+)"', html)
        self.assertEqual(len(ids), len(set(ids)))
        self.assertLessEqual(set(re.findall(r"url\(#([^)]+)\)", html)), set(ids))

    def test_local_files_are_checked_and_images_keep_their_shape(self):
        html = (brand.SITE / "index.html").read_text(encoding="utf-8")
        local = {url for url in re.findall(r'\s(?:href|src)="([^"]+)"', html)
                 if not url.startswith(("https://", "mailto:", "/", "#"))}
        self.assertEqual(local, set(portal.PUBLIC) - {"sw.js"})
        for name, width, height in re.findall(r'<img [^>]*src="([^"]+\.png)" width="(\d+)" height="(\d+)"', html):
            with self.subTest(name=name):
                header = (brand.SITE / name).read_bytes()[16:24]
                size = int.from_bytes(header[:4], "big"), int.from_bytes(header[4:], "big")
                self.assertEqual((int(width), int(height)), size)


if __name__ == "__main__":
    main()
