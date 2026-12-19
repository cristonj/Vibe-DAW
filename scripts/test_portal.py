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
            self.assertIn("Public download coming soon", html)
            self.assertNotIn("downloads/", html)
            self.assertNotRegex(html, r'<style|\sstyle=|\son\w+=|<script(?![^>]*\ssrc=)')
            self.assertEqual(len(re.findall(r'<img src="footer/', html)), 3)
            for link in re.findall(r'\s(?:href|src)="([^"]+)"', html):
                if not link.startswith(("https://", "mailto:", "/", "#")):
                    self.assertTrue((out / link).is_file(), link)
            (out / "should-not-ship.exe").write_bytes(b"")
            with self.assertRaises(ValueError):
                portal.stage(output=out)


if __name__ == "__main__":
    main()
