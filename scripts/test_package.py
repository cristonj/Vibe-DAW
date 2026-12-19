"""Offline checks for local Windows packaging."""
from contextlib import redirect_stdout
from hashlib import sha256
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from unittest.mock import patch

import package

PE_OFFSET = 64
X64_EXE = b"MZ".ljust(60, b"\0") + PE_OFFSET.to_bytes(4, "little") + b"PE\0\0\x64\x86 synthetic"
ARM64_EXE = X64_EXE.replace(b"\x64\x86", b"\x64\xaa")
INSTALLER = bytes.fromhex("D0CF11E0A1B11AE1") + b" synthetic"


class WindowsTest(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.exe = self.root / "target/release/vibe.exe"
        self.exe.parent.mkdir(parents=True)
        self.exe.write_bytes(X64_EXE)
        self.out = self.root / "target/dist/windows"

    def build(self, msi=INSTALLER):
        with patch.multiple(package, ROOT=self.root, OUT=self.out), \
             patch.object(package, "installer", return_value=msi), redirect_stdout(StringIO()):
            package.package()

    def test_builds_outside_site_and_checksums_match(self):
        self.assertNotIn("site", package.OUT.parts)
        self.build()
        self.assertEqual((self.out / package.EXE).read_bytes(), X64_EXE)
        self.assertEqual((self.out / package.MSI).read_bytes(), INSTALLER)
        for line in (self.out / package.SUMS).read_text().splitlines():
            digest, name = line.split("  ")
            self.assertEqual(sha256((self.out / name).read_bytes()).hexdigest(), digest)
        self.assertEqual(len((self.out / package.SUMS).read_text().splitlines()), 2)

    def test_invalid_build_never_replaces_previous_files(self):
        self.build()
        previous = {p: p.read_bytes() for p in self.out.iterdir()}
        with self.assertRaisesRegex(SystemExit, "Windows Installer package"):
            self.build(b"invalid")
        self.exe.write_bytes(ARM64_EXE)
        with self.assertRaisesRegex(SystemExit, "Windows x64 executable"):
            self.build()
        self.assertEqual({p: p.read_bytes() for p in self.out.iterdir()}, previous)

    def test_refuses_bad_tool_download_before_extracting(self):
        with patch.object(package, "ROOT", self.root), patch.object(package, "download", return_value=b"bad"):
            with self.assertRaisesRegex(SystemExit, "WiX checksum mismatch"):
                package.installer(self.exe)


if __name__ == "__main__":
    main()
