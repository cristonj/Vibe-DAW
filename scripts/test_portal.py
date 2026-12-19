from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
import re

import portal


class PublicPortal(TestCase):
    def test_preview_is_complete_and_contains_no_local_builds(self):
        with TemporaryDirectory() as temp:
            out = Path(temp)
            portal.stage(output=out)
            html = (out / "index.html").read_text(encoding="utf-8")
            self.assertIn(portal.RELEASES, html)
            self.assertIn("Private preview", html)
            self.assertEqual(html.count('class="download"'), 1)
            self.assertEqual(html.count('<img '), 1)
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
            self.assertIn('aria-describedby="windows-notice"', connection)
            self.assertIn("without uploading local files", connection)
            self.assertIn("Save to cloud", connection)
            self.assertIn('href="mailto:jacksoncris44@gmail.com?subject=Delete%20my%20Vibe%20account"', connection)
            self.assertNotIn("connect.js", html)
            self.assertNotIn("firebase", html.lower())
            self.assertNotIn("AIza", (out / "connect" / "connect.js").read_text(encoding="utf-8"))
            (out / "should-not-ship.exe").write_bytes(b"")
            with self.assertRaises(ValueError):
                portal.stage(output=out)


if __name__ == "__main__":
    main()
