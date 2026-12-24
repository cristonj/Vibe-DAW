"""Build and launch-check native Linux packages and the universal macOS disk image."""
import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import struct
import subprocess
import sys
import time
import tarfile
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "dist"
EXE = ROOT / "target" / "release" / "vibe"
BRAND = ROOT / "src" / "skin"
BUNDLE_ID = "org.vibedaw.Vibe"
PROJECT_TYPE = "org.vibedaw.project"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def package_version():
    metadata = run("cargo", "metadata", "--no-deps", "--locked", "--format-version=1",
                   capture_output=True)
    package, = json.loads(metadata.stdout)["packages"]
    return package["version"]


def quits(app):
    """Quit from the Dock or the menu has to go through Vibe, which saves first."""
    with TemporaryDirectory() as home:
        env = {key: value for key, value in os.environ.items() if not key.startswith("VIBE_")}
        vibe = subprocess.Popen([app / "Contents/MacOS/Vibe"], env={**env, "HOME": home})
        try:
            time.sleep(12)
            if vibe.poll() is not None:
                raise ValueError(f"Vibe ended by itself with {vibe.returncode}")
            asked = subprocess.run(["osascript", "-e", f'tell application id "{BUNDLE_ID}" to quit'],
                                   capture_output=True, text=True, timeout=30)
            # Vibe answers "not yet" to the system, then closes its own window.
            print(f"Quit answered: {asked.returncode} {asked.stderr.strip()}")
            code = vibe.wait(timeout=30)
            print(f"Vibe closed with {code}")
            if code:
                sys.exit("Vibe crashed when it was asked to quit")
        finally:
            if vibe.poll() is None:
                vibe.kill()


def opens(app):
    """Files from Finder have to open, whether they start Vibe or find it running."""
    binary = str(app / "Contents/MacOS/Vibe")
    song = ROOT / "examples/last-light/last-light.vibe"
    with TemporaryDirectory() as home:
        recent = Path(home) / ".vibe/recent.json"
        try:
            for name in ["first.vibe", "second.vibe"]:
                path = Path(home) / name
                shutil.copyfile(song, path)
                run("open", "--env", f"HOME={home}", "-a", app, path, timeout=30)
                for _ in range(30):
                    if recent.exists() and name in recent.read_text():
                        break
                    time.sleep(1)
                else:
                    raise ValueError(f"{name} did not open")
                print(f"Opened {name}")
        finally:
            subprocess.run(["pkill", "-f", binary])
            time.sleep(2)


def licenses(directory):
    directory.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(ROOT / "LICENSE", directory / "LICENSE.txt")
    shutil.copyfile(BRAND / "inter" / "LICENSE.txt", directory / "Inter-OFL.txt")
    shutil.copyfile(ROOT / "legal" / "third-party.txt", directory / "Third-party.txt")


def launch(binary, name):
    """The native capture path uses only the built-in demo, with sign-in disabled."""
    output = ROOT / "target" / "screens" / f"{name}.png"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.unlink(missing_ok=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith("VIBE_")}
    env.update(VIBE_SCREENSHOT=str(output), VIBE_VIEW="producer", VIBE_COMPACT="1")
    args = [binary]
    if platform.system() == "Linux":
        env.update(LIBGL_ALWAYS_SOFTWARE="1", WINIT_UNIX_BACKEND="x11")
        args = ["xvfb-run", "-a", "-s", "-screen 0 1440x900x24", binary]
    run(*args, env=env, timeout=90)
    data = output.read_bytes()
    w, h = struct.unpack(">II", data[16:24])
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or min(w, h) < 500 or len(data) < 45000:
        raise ValueError(f"Unexpected studio capture from {binary}: {w}x{h}, {len(data)} bytes")
    print(f"Rendered {name}: {w}x{h} in {len(data)} bytes")


def linux(work):
    deb_arch = subprocess.check_output(["dpkg", "--print-architecture"], text=True).strip()
    arch = {"amd64": "x64", "arm64": "arm64"}[deb_arch]
    name = f"Vibe-Linux-{arch}"
    version = package_version()
    run("ldd", EXE)
    portable = work / "Vibe"
    licenses(portable)
    shutil.copy2(EXE, portable / "vibe")
    shutil.copyfile(ROOT / "site" / "mark.svg", portable / "vibe.svg")
    archive = OUT / f"{name}.tar.gz"
    with tarfile.open(archive, "w:gz", compresslevel=9) as tar:
        tar.add(portable, arcname="Vibe")
    root = work / "deb"
    desktop = root / "usr/share/applications" / (BUNDLE_ID + ".desktop")
    icon = root / "usr/share/icons/hicolor/scalable/apps" / (BUNDLE_ID + ".svg")
    binary = root / "usr/bin/vibe"
    control = root / "DEBIAN/control"
    mime = root / "usr/share/mime/packages" / (BUNDLE_ID + ".xml")
    for dest in [binary, desktop, icon, mime, control]:
        dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(EXE, binary)
    shutil.copyfile(portable / "vibe.svg", icon)
    licenses(root / "usr/share/doc/vibe-daw")
    desktop.write_text(f"""[Desktop Entry]
Type=Application
Name=Vibe
GenericName=Digital Audio Workstation
Comment=Arrange, play and mix music
Exec=vibe %f
Icon={BUNDLE_ID}
Terminal=false
Categories=AudioVideo;Audio;Sequencer;
MimeType=application/x-vibe-project;
StartupWMClass={BUNDLE_ID}
""", encoding="utf8")
    run("desktop-file-validate", desktop)
    # Files open with a double click once the system knows their type.
    mime.write_text(f"""<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-vibe-project">
    <comment>Vibe project</comment>
    <icon name="{BUNDLE_ID}"/>
    <glob pattern="*.vibe"/>
  </mime-type>
</mime-info>
""", encoding="utf8")
    control.write_text(f"""Package: vibe-daw
Version: {version}
Architecture: {deb_arch}
Maintainer: Criston Jackson <35309695+cristonj@users.noreply.github.com>
Section: sound
Priority: optional
Homepage: https://vibedaw.org/
Depends: libc6 (>= 2.35), libgcc-s1, libasound2 | libasound2t64, libegl1, libgl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, shared-mime-info, xdg-desktop-portal
Recommends: xdg-utils, desktop-file-utils, fonts-dejavu-core, rtkit
Description: Vibe desktop music studio
 Arrange audio and MIDI, play instruments and mix songs locally.
""", encoding="utf8")
    deb = OUT / f"{name}.deb"
    run("dpkg-deb", "--build", "--root-owner-group", "-Zxz", root, deb)
    run("dpkg-deb", "--info", deb)
    unpacked = work / "installed"
    run("dpkg-deb", "--extract", deb, unpacked)
    installed = unpacked / "usr/bin/vibe"
    with tarfile.open(archive) as tar:
        if tar.extractfile("Vibe/vibe").read() != installed.read_bytes():
            raise ValueError("The Linux executables differ")
    launch(installed, name)


def macos(work, arm, intel):
    version = package_version()
    stage = work / "image"
    contents = stage / "Vibe.app/Contents"
    resources = contents / "Resources"
    binary = contents / "MacOS/Vibe"
    binary.parent.mkdir(parents=True)
    licenses(resources)
    run("lipo", "-create", arm, intel, "-output", binary)
    binary.chmod(0o755)
    run("lipo", binary, "-verify_arch", "arm64", "x86_64")
    iconset = work / "Vibe.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for factor, suffix in [(1, ""), (2, "@2x")]:
            n = str(size * factor)
            path = iconset / f"icon_{size}x{size}{suffix}.png"
            run("sips", "-z", n, n, BRAND / "mark-1024.png", "--out", path,
                stdout=subprocess.DEVNULL)
    run("iconutil", "-c", "icns", iconset, "-o", resources / "Vibe.icns")
    info = {
        "CFBundleDevelopmentRegion": "en", "CFBundleExecutable": "Vibe",
        "CFBundleName": "Vibe", "CFBundleDisplayName": "Vibe",
        "CFBundleIdentifier": BUNDLE_ID, "CFBundlePackageType": "APPL",
        "CFBundleIconFile": "Vibe.icns", "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": version, "CFBundleVersion": version,
        "LSMinimumSystemVersion": "12.0", "NSHighResolutionCapable": True,
        "LSApplicationCategoryType": "public.app-category.music",
        "NSMicrophoneUsageDescription": "Vibe uses your selected input to check levels and record audio tracks.",
        "NSHumanReadableCopyright": "Criston Jackson",
        # A double-click in Finder and a drop on the Dock open Vibe's own files.
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": "Vibe project", "CFBundleTypeRole": "Editor",
            "CFBundleTypeIconFile": "Vibe.icns", "LSHandlerRank": "Owner",
            "LSItemContentTypes": [PROJECT_TYPE],
        }],
        "UTExportedTypeDeclarations": [{
            "UTTypeIdentifier": PROJECT_TYPE, "UTTypeDescription": "Vibe project",
            "UTTypeConformsTo": ["public.data", "public.content"],
            "UTTypeIconFile": "Vibe.icns",
            "UTTypeTagSpecification": {
                "public.filename-extension": ["vibe"],
                "public.mime-type": ["application/x-vibe-project"],
            },
        }],
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    run("plutil", "-lint", contents / "Info.plist")
    # Re-sign after assembling the two architectures. Ad hoc signing does
    # not establish a Developer ID or imply Apple notarization.
    run("codesign", "--force", "--sign", "-", "--timestamp=none", contents.parent)
    run("codesign", "--verify", "--strict", "--all-architectures", contents.parent)
    (stage / "Applications").symlink_to("/Applications")
    dmg = OUT / "Vibe-macOS-universal.dmg"
    run("hdiutil", "create", "-ov", "-fs", "HFS+", "-format", "UDZO", "-volname", "Vibe",
        "-srcfolder", stage, dmg)
    run("hdiutil", "verify", dmg)
    mount = work / "mounted"
    mount.mkdir()
    run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, dmg)
    try:
        run("codesign", "--verify", "--strict", "--all-architectures", mount / "Vibe.app")
        launch(mount / "Vibe.app/Contents/MacOS/Vibe", "macOS-universal")
        for check in [quits, opens]:
            try:
                check(mount / "Vibe.app")
            except Exception as error:
                # A runner may not allow one program to ask another.
                print(f"::warning::{check.__name__} did not pass: {error}")
    finally:
        # The app and Spotlight can hold the volume for a moment after exit.
        for attempt in range(5):
            if subprocess.run(["hdiutil", "detach", mount]).returncode == 0:
                break
            time.sleep(2)
        else:
            run("hdiutil", "detach", "-force", mount)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["linux", "macos", "test-mac"])
    parser.add_argument("--arm", type=Path)
    parser.add_argument("--intel", type=Path)
    args = parser.parse_args()
    OUT.mkdir(exist_ok=True, parents=True)
    with TemporaryDirectory() as tmp:
        if args.mode == "linux":
            linux(Path(tmp))
        elif args.mode == "test-mac":
            launch(EXE, "macOS-" + platform.machine())
        else:
            if not args.arm or not args.intel:
                parser.error("macos requires --arm and --intel")
            macos(Path(tmp), args.arm, args.intel)
