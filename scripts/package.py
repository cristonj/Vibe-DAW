"""Build the unsigned Windows installer and portable app outside the website."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile
import os
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "dist" / "windows"
EXE = "Vibe-Windows-x64.exe"
MSI = "Vibe-Windows-x64.msi"
SUMS = "SHA256SUMS.txt"
WIX = "https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip"
WIX_HASH = "6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31"


def download(url):
    with urlopen(url, timeout=90) as response:
        data = response.read(64 * 1024 * 1024 + 1)
    if len(data) > 64 * 1024 * 1024:
        sys.exit("Unexpected package size")
    return data


def setup_window(cache):
    """Build the setup window as one library that needs no Visual C++ runtime."""
    target = cache / "setup"
    flags = {"RUSTFLAGS": "-C target-feature=+crt-static", "CARGO_TARGET_DIR": str(target)}
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", "x86_64-pc-windows-msvc"],
                   cwd=ROOT / "scripts" / "installer", env={**os.environ, **flags}, check=True)
    return target / "x86_64-pc-windows-msvc" / "release" / "vibe_setup.dll"


def installer(executable):
    import tomllib

    cache = ROOT / "target" / "packaging"
    cache.mkdir(parents=True, exist_ok=True)
    archive = cache / "wix314-binaries.zip"
    if not archive.exists():
        archive.write_bytes(download(WIX))
    if sha256(archive.read_bytes()).hexdigest() != WIX_HASH:
        sys.exit(f"WiX checksum mismatch. Remove {archive} and retry.")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    with TemporaryDirectory(dir=cache) as tmp:
        temp = Path(tmp)
        with ZipFile(archive) as wix:
            wix.extractall(temp)
        setup = setup_window(cache)
        subprocess.run([temp / "candle.exe", "-nologo", "-arch", "x64", f"-dVersion={version}",
                        f"-dExecutable={executable}", f"-dSetup={setup}",
                        f"-dIcon={ROOT / 'src' / 'skin' / 'vibe.ico'}",
                        ROOT / "scripts" / "Vibe.wxs"], cwd=temp, check=True)
        subprocess.run([temp / "light.exe", "-nologo", "-out", MSI, "Vibe.wixobj"], cwd=temp, check=True)
        # Decompile without installing or touching a running copy of Vibe.
        subprocess.run([temp / "dark.exe", "-nologo", "-x", "extracted", MSI,
                        "-o", "verified.wxs"], cwd=temp, check=True)
        if (temp / "extracted/File/App").read_bytes() != executable.read_bytes():
            sys.exit("Installed and portable Vibe executables differ")
        if (temp / "extracted/MsiEmbeddedUI/VibeSetup").read_bytes() != setup.read_bytes():
            sys.exit("The installer is missing its setup window")
        return (temp / MSI).read_bytes()


def package():
    path = ROOT / "target" / "release" / "vibe.exe"
    data = path.read_bytes()
    pe = int.from_bytes(data[60:64], "little")
    if data[:2] != b"MZ" or data[pe:pe + 6] != b"PE\0\0\x64\x86":
        sys.exit("Expected a Windows x64 executable")
    files = {EXE: data, MSI: installer(path)}
    if not files[MSI].startswith(bytes.fromhex("D0CF11E0A1B11AE1")):
        sys.exit("Expected a Windows Installer package")
    digest = "".join(f"{sha256(data).hexdigest()}  {name}\n" for name, data in files.items()).encode()
    files[SUMS] = digest
    OUT.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        (OUT / name).write_bytes(data)
    print(digest.decode().strip())


if __name__ == "__main__":
    package()
