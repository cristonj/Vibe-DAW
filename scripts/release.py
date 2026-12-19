"""Validate the app artifacts from one desktop build and stage the public release."""
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import argparse
import tarfile
import tomllib

import portal


def require(ok, message):
    if not ok:
        raise ValueError(message)


def deb_files(raw):
    require(raw.startswith(b"!<arch>\n"), "Expected a Debian archive")
    pos = 8
    members = {}
    while pos < len(raw):
        head = raw[pos:pos + 60]
        require(head[-2:] == bytes((96, 10)), "Bad ar member")
        name = head[:16].decode().strip().rstrip("/")
        length = int(head[48:58])
        pos += 60
        require(0 <= length <= len(raw) - pos and name not in members, "Invalid ar member")
        members[name] = raw[pos:pos + length]
        pos += length + (length % 2)
    require(members.get("debian-binary") == b"2.0\n", "Invalid Debian version")
    return members


def tar_entry(data, name, executable=False):
    with tarfile.open(fileobj=BytesIO(data), mode="r:*") as archive:
        item = archive.getmember(name)
        require(item.isfile() and item.size < 65_000_000, f"Invalid {name}")
        if executable:
            require(item.mode & 0o111 == 0o111, f"Missing execute permissions on {name}")
        return archive.extractfile(item).read()


def check_linux(files, arch, machine, deb_arch):
    name = f"Vibe-Linux-{arch}"
    deb = deb_files(files[name + ".deb"])
    metadata = tar_entry(deb["control.tar.xz"], "./control").decode().splitlines()
    require(f"Version: {portal.VERSION}" in metadata, "Wrong Debian package version")
    require(f"Architecture: {deb_arch}" in metadata, "Wrong Debian architecture")
    installed = tar_entry(deb["data.tar.xz"], "./usr/bin/vibe", True)
    archive = tar_entry(files[name + ".tar.gz"], "Vibe/vibe", True)
    require(archive == installed, "Linux builds differ")
    require(installed.startswith(b"\x7fELF\x02\x01") and
            int.from_bytes(installed[18:20], "little") == machine, f"Wrong ELF for {arch}")
    print(f"Validated {arch} DEB and portable executable ({len(archive):,} bytes)")


def prepare(source, output):
    version = tomllib.loads((Path(__file__).resolve().parents[1] / "Cargo.toml").read_text())["package"]["version"]
    require(version == portal.VERSION, "Portal version must match Cargo.toml")
    portal.validate_downloads((portal.brand.SITE / "index.html").read_text(encoding="utf-8"))
    candidates = list(source.glob("*/dist/*"))
    candidates += list((source / "windows-x64").glob("Vibe-Windows-*"))
    files = {p.name: p.read_bytes() for p in candidates if p.is_file()}
    require(len(files) == len(candidates) and set(files) == set(portal.PACKAGES) - {"SHA256SUMS.txt"},
            f"Unexpected release contents: {sorted(files)}")
    require(files["Vibe-macOS-universal.dmg"][-512:-508] == b"koly", "Bad DMG footer")
    exe = files["Vibe-Windows-x64.exe"]
    pe = int.from_bytes(exe[60:64], "little")
    require(exe[:2] == b"MZ" and exe[pe:pe + 6] == b"PE\0\0\x64\x86", "Bad x64 PE header")
    require(files["Vibe-Windows-x64.msi"].startswith(bytes.fromhex("D0CF11E0A1B11AE1")),
            "Bad Windows installer header")
    check_linux(files, "x64", 62, "amd64")
    check_linux(files, "arm64", 183, "arm64")
    manifest = "".join(f"{sha256(data).hexdigest()}  {name}\n" for name, data in sorted(files.items()))
    files["SHA256SUMS.txt"] = manifest.encode()
    output.mkdir(parents=True, exist_ok=True)
    require(not any(output.iterdir()), "Choose an empty output folder")
    for name, data in files.items():
        (output / name).write_bytes(data)
    print(manifest, end="")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Directory containing the extracted workflow artifacts")
    parser.add_argument("output", type=Path, help="Empty directory outside the website")
    args = parser.parse_args()
    prepare(args.source, args.output)
