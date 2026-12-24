"""Refresh the README, guide and landing page from native Vibe demo views."""
import argparse
import ctypes
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
# Pixels of the full and the compact window.
FRAME = {False: (1800, 1080), True: (1250, 850)}
# Vibe at 125% Windows scaling. Fail on different dimensions instead of
# stretching the screenshot or silently cutting a control in half.
VIEWS = (
    ("producer", "song", False, "studio", None),
    ("threads", "threads", True, "threads", None),
    ("producer", "song", False, "activity", (1356, 119, 1800, 624)),
    ("settings", "settings", True, "settings", (106, 62, 1144, 787)),
    ("usage", "settings", True, "usage", (106, 62, 1144, 787)),
    ("mixer", "song", True, "mixer", (1, 500, 890, 812)),
    ("rack", "song", True, "rack", (1, 500, 890, 812)),
    ("record", "record", True, "recording", (345, 191, 906, 661)),
    ("automation", "automation", True, "automation", (1, 500, 890, 812)),
    ("autocomplete", "autocomplete", False, "autocomplete", (0, 556, 1288, 1039)),
    ("accepted", "accepted", False, "accepted", (0, 556, 1288, 1039)),
    ("roll", "roll", False, "piano", (1, 558, 1356, 1041)),
    ("lyric", "song", True, "lyrics", (1, 500, 890, 812)),
    ("drums", "drums", True, "drums", (1, 500, 890, 812)),
    ("suggestion", "suggest-lyric", True, "lyric-suggestion", (322, 450, 876, 674)),
    ("prompter", "prompter", False, "prompter", (360, 252, 1440, 792)),
    ("score", "song", False, "score", None),
    # One complete bar of guitar and piano, with room for both clefs.
    ("score", "song", False, "score-detail", (389, 171, 1000, 819)),
    ("history", "song", True, "history", (219, 47, 1031, 803)),
    ("connect", "connect", True, "projects", (331, 176, 919, 674)),
    ("cloud", "cloud", True, "cloud", (331, 213, 919, 637)),
)


def display_scale():
    """The scale of the main display, which may differ from the one captured at."""
    ctypes.windll.user32.SetProcessDPIAware()
    return ctypes.windll.user32.GetDpiForSystem() / 96


def capture(exe, folder):
    scale = display_scale()
    # A fresh profile, so the musician's own layout never moves a crop.
    home = folder / "home"
    home.mkdir(exist_ok=True)
    for name, view, compact in dict.fromkeys(row[:3] for row in VIEWS):
        env = {key: value for key, value in os.environ.items() if not key.startswith("VIBE_")}
        env.update(USERPROFILE=str(home), VIBE_SCREENSHOT=str(folder / f"{name}.png"), VIBE_VIEW=view,
                   VIBE_CAPTURE_SCALE="1.25",
                   VIBE_CAPTURE_SIZE="x".join(str(n / scale) for n in FRAME[compact]))
        if name == "settings":
            env["VIBE_PAGE"] = "providers"
        elif name == "usage":
            env["VIBE_PAGE"] = "usage"
        elif name == "roll":
            env["VIBE_TRAY"] = "388"
        # These views use Afterglow or their own timed lyric fixtures.
        if name not in ("drums", "threads", "suggestion", "prompter"):
            env["VIBE_SONG"] = str(ROOT / "examples/last-light/last-light.vibe")
        if name == "lyric":
            env["VIBE_DOCK"] = "cues"
        elif name == "rack":
            env["VIBE_DOCK"] = "rack"
        elif name in ("history", "score"):
            env["VIBE_MENU"] = name
        if compact:
            env["VIBE_COMPACT"] = "1"
        config = subprocess.STARTUPINFO()
        config.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        config.wShowWindow = subprocess.SW_HIDE
        subprocess.run([exe], cwd=exe.parent, env=env, startupinfo=config, timeout=25, check=True)


def refresh(folder, suffix):
    ready = {}
    for name, _, compact, target, box in VIEWS:
        src = folder / f"{name}{suffix}.png"
        with Image.open(src) as frame:
            size = FRAME[compact]
            if frame.size != size:
                raise ValueError(f"{src} expected {size}, got {frame.size}. Check display scaling.")
            # A change to Producer's width can cut the last editor control off
            # even when the window dimensions are identical.
            if target in ("drums", "piano", "lyrics", "automation", "mixer", "rack", "activity"):
                left, top, right, bottom = box
                divider = left if target == "activity" else right
                for y in (top + 20, (top + bottom) // 2, bottom - 22):
                    pixel = frame.getpixel((divider, y))
                    if max(abs(c - b) for c, b in zip(pixel, (46, 46, 46))) > 8:
                        raise ValueError(f"{src} no longer aligns with the Producer divider at x={divider}")
            image = frame.crop(box) if box else frame.copy()
            if image.getextrema()[3] != (255, 255):
                raise ValueError(f"Unexpected transparency in {src}")
            ready[target] = image.convert("RGB")
    for target, image in ready.items():
        image.save(SITE / f"{target}.webp", quality=90, method=6)
        print(target, image.size)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path,
                        default=Path(os.environ["LOCALAPPDATA"]) / "Programs/Vibe/Vibe.exe")
    parser.add_argument("--captures", type=Path, help="Use existing local demo captures")
    parser.add_argument("--suffix", default="", help="Suffix of existing capture names")
    args = parser.parse_args()
    if args.captures:
        refresh(args.captures, args.suffix)
    else:
        with TemporaryDirectory() as name:
            folder = Path(name)
            capture(args.exe.resolve(), folder)
            refresh(folder, "")
