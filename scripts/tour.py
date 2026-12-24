"""Refresh the pictures in the landing page's tour, from native Vibe demo views.

Each one is captured as a whole window of 1280 x 768 points at 2.25 times that
size. site/style.css says which part each figure frames, and only that part is
published, at two sizes, with another cut where a phone frames it differently.
The songs are written below. Requires NumPy and Pillow.
"""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
from datetime import datetime, timedelta, timezone
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import wave

import numpy as np
from PIL import Image

from screenshots import ROOT, SITE, display_scale

DEMO = ROOT / "examples/last-light/last-light.vibe"
WINDOW, SCALE = (2880, 1728), 2.25
# The desk of 48 channels needs a far wider window. Keep its strips and faders.
DESK, DESK_SCALE, STRIPS = (9100, 1240), 2, (528, 650, 8268, 1172)
AGENTS = ";".join((
    "Write the strings=claude-opus-5-6", "Bass line for eight bars=gpt-6.3-astra",
    "Bells between the beats=gemini-4-neon", "Hi-hats with a lift=claude-opus-5-6",
    "Harmony under the lead=gpt-6.3-astra", "Lead melody=claude-opus-5-6",
    "Drums with a fill=gemini-4-neon", "Chords in A minor=gpt-6.3-astra"))
TEAM = {"TEAM": AGENTS, "STEP": 8, "BEAT": 0}
WIDE = TEAM | {"FOLD": 1}
LEAD = TEAM | {"DOCK": "editor", "TRACK": 5, "CLIP": 0, "TRAY": 432}
TAKE = {"DOCK": "editor", "TRACK": 0, "CLIP": 0, "BEAT": 0}
SOLO = TAKE | {"SOLO": 1, "TRAY": 440}
# Picture, view, song, and the VIBE_ settings that arrange the window.
SHOTS = (
    ("live", "landing", None, {}),
    ("suggest", "autocomplete", DEMO, {"TRAY": 440}),
    ("accepted", "accepted", DEMO, {"TRAY": 440}),
    ("providers", "settings", None, {"PAGE": "providers"}),
    ("usage", "settings", None, {"PAGE": "usage"}),
    ("working", "team", "empty", WIDE | {"STEP": 0}),
    ("merged", "team", "merged", WIDE),
    ("clip-first", "team", "merged", LEAD),
    ("clip-yours", "team", "yours", LEAD),
    ("clip-theirs", "team", "theirs", LEAD),
    ("clip-both", "team", "both", LEAD),
    ("conflict", "team", "conflict", WIDE | {"TRACK": 1}),
    ("compare", "team", "both", WIDE | {"TRACK": 5, "COMPARE": "merged.vibe"}),
    ("history", "team", "merged", WIDE | {"MENU": "history", "HISTORY": "log.json"}),
    ("take", "team", "guitar", SOLO),
    ("score", "team", "guitar", SOLO | {"MENU": "score", "HEARD": 1}),
    ("lyrics", "suggest-lyric", None, {"TRAY": 400}),
    ("words", "song", DEMO, {"DOCK": "cues", "MENU": "word-focus", "TRAY": 400}),
    ("prompter", "prompter", None, {}),
    ("record", "record", DEMO, {"PUNCH": 1}),
    ("roll", "roll", DEMO, {"TRAY": 440}),
    ("drums", "drums", None, {"TRAY": 440}),
    ("audio", "team", "drums", TAKE | {"TRAY": 500}),
    ("sampler", "song", DEMO, {"TRACK": 2, "CLIP": 0, "MENU": "instrument"}),
    ("effects", "song", DEMO, {"MENU": "effects"}),
    ("automation", "automation", DEMO, {"TRAY": 440}),
    ("export", "mix", DEMO, {}),
    ("mixer", "team", "desk", {"LEVELS": 1, "TRAY": 440, "TRACK": 0, "BEAT": 0}),
)
# Figures that show something other than the picture of the same name.
FIGURES = {"live-all": "live", "live-panel": "live", "live-mixer": "live", "restore": "history", "notation": "score"}
CLASSES = {"working": "swarm", "merged": "swarm"} | dict.fromkeys(
    ("clip-first", "clip-yours", "clip-theirs", "clip-both"), "clip")
NAMES = (*(name for name, *_ in SHOTS if name not in ("live", "score", "mixer")), *FIGURES)
PHONE = "(max-width:760px)"
# The page never shows a figure wider than this many times its size in points.
SMALL = 1.45
RATE = 48000


def song(name, key, bpm, beats, tracks, sample=None, cues=()):
    return {"format": "vibe-project", "version": 3, "samples": [sample] if sample else [],
            "project": {"name": name, "key": key, "bpm": bpm, "swing": 0, "repeat": True,
                        "loop_start": 0, "loop_end": beats, "master_db": 0, "tracks": tracks,
                        "cues": [{"id": identity(text), "start": start, "text": text, "lyric": False} for start, text in cues]}}


def track(name, sound, clips=(), db=-6., pan=0.):
    # The same name always gets the same id, so Compare can match two versions.
    for clip in clips:
        clip.setdefault("id", identity(f"{name} {clip['start']}"))
    return {"id": identity(name), "name": name, "sound": sound, "clips": list(clips), "volume_db": db,
            "pan": pan, "mute": False, "solo": False, "cutoff": 20000., "delay": 0., "drive": 0., "space": 0.}


def clip(name, start, length, notes=(), **more):
    return {"name": name, "start": start, "length": length, "notes": list(notes), "muted": False,
            "sample": None, "offset": 0, "reverse": False, "repeat": False, "gain_db": 0,
            "semitones": 0, "fade_in": 0, "fade_out": 0} | more


def note(pitch, step, length, velocity=None, **more):
    """A note counted in sixteenths. The first of each beat is a little louder."""
    velocity = velocity or (.66 if step % 4 else .82)
    return {"pitch": pitch, "start": step / 4, "duration": length / 4, "velocity": velocity} | more


def identity(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def night_bus():
    """Eight bars in A minor by eight agents, in the order their parts landed.
    site/landing.js plays the same notes."""
    roots = (45, 41, 36, 43, 45, 41, 38, 40)
    names = ("Am7", "Fmaj7", "C", "G", "Am7", "Fmaj7", "Dm7", "E7")
    chords = ((57, 60, 64, 67), (57, 60, 64, 65), (55, 60, 64), (55, 59, 62),
              (57, 60, 64, 67), (57, 60, 64, 65), (57, 60, 62, 65), (56, 59, 62, 64))
    strings = ((69, 76), (69, 77), (67, 76), (67, 74), (72, 76), (72, 77), (69, 77), (68, 76))
    bells = ((81, 84, 88, 91), (81, 84, 89, 88), (79, 84, 88, 84), (79, 83, 86, 91),
             (81, 84, 88, 91), (81, 84, 89, 93), (81, 86, 89, 93), (80, 83, 88, 92))
    # Where each note of the melody starts, then the lead and the harmony below it.
    steps = (((0, 4), (4, 2), (6, 4), (12, 4)), ((0, 6), (8, 4), (12, 4)), ((0, 4), (4, 4), (8, 6)), ((0, 6), (8, 8)),
             ((0, 4), (4, 2), (6, 4), (12, 4)), ((0, 6), (8, 4), (12, 4)), ((0, 4), (4, 4), (8, 6)), ((0, 6), (8, 8)))
    lead = ((76, 74, 72, 69), (72, 69, 67), (67, 72, 76), (74, 71), (76, 74, 72, 76), (77, 76, 72), (74, 77, 81), (80, 76))
    harmony = ((72, 71, 69, 64), (69, 65, 64), (64, 67, 72), (71, 67), (72, 71, 69, 72), (72, 72, 69), (69, 74, 77), (76, 71))
    sing = lambda voice: lambda bar: [(p, *at) for p, at in zip(voice[bar], steps[bar])]

    def drums(bar):
        fill = [(38, 14, 1), (38, 15, 1)] if bar in (3, 7) else []
        return [(36, 0, 2), (38, 4, 2), (36, 7, 2), (36, 10, 2), (38, 12, 2), *fill]

    def hats(bar):
        lift = (46, 14, 2) if bar % 4 == 3 else (42, 14, 1)
        return [*((42, step, 1) for step in range(0, 14, 2)), lift, *([] if bar % 2 else [(42, 15, 1)])]

    def bass(bar):
        return [(roots[bar] + up, step, length) for up, step, length in
                ((0, 0, 3), (0, 3, 2), (12, 6, 2), (0, 8, 3), (7, 11, 2), (12, 14, 2))]

    def part(name, sound, notes, clips, db, pan=0.):
        bars = 8 // len(clips)
        return track(name, sound, [
            clip(title, i * bars * 4, bars * 4, (
                note(pitch, bar * 16 + step, length) for bar in range(bars)
                for pitch, step, length in notes(i * bars + bar)))
            for i, title in enumerate(clips)], db, pan)

    return song("Night Bus", "A minor", 100, 32, [
        part("Strings", "pad", lambda bar: [(p, 0, 16) for p in strings[bar]], ("Verse", "Hook"), -14),
        part("Bass", "bass", bass, ("Verse line", "Hook line"), -6),
        part("Bells", "bell", lambda bar: [(p, 2 + i * 4, 2) for i, p in enumerate(bells[bar])], ("Arpeggio",) * 2, -16, -.3),
        part("Hats", "drums", hats, ("Eighths", "Lift") * 2, -12, .18),
        part("Harmony", "pluck", sing(harmony), ("Call", "Answer") * 2, -13, .25),
        part("Lead", "lead", sing(lead), ("Call", "Answer") * 2, -8),
        part("Drums", "drums", drums, ("Groove", "Fill") * 2, -4),
        part("Keys", "keys", lambda bar: [(p, *at) for at in ((0, 5), (6, 4), (12, 3)) for p in chords[bar]], names, -9, -.2),
    ], cues=((0, "Verse"), (16, "Hook")))


def merges(base):
    """One clip edited twice, then an edit that can't be combined with yours.
    These are what `mvc merge` returned for the same edits."""
    def edited(name, change):
        out = deepcopy(base)
        tracks = out["project"]["tracks"]
        change(next(t for t in tracks if t["name"] == name)["clips"][0]["notes"], tracks)
        return out

    def yours(notes, _):
        notes[-1]["duration"] = .5
        notes += [note(69, 30, 1, .8), note(71, 31, 1, .8)]

    def theirs(notes, _):
        notes += [note(*at, .62, color=14) for at in (
            (72, 0, 4), (71, 4, 2), (69, 6, 4), (64, 12, 4), (69, 16, 6), (65, 24, 4), (64, 28, 2))]

    def both(notes, tracks):
        last = [notes.pop()]
        theirs(notes, tracks)
        yours(last, tracks)
        notes += last

    def conflict(notes, tracks):
        walk = [note(root + up, bar * 16 + 3 + i * 2, 1.6, .7) for bar, root in enumerate((45, 41, 36, 43))
                for i, up in enumerate((12, 7, 10, 12, 7, 3))]
        mine = tracks[1]["clips"][0]
        held = [n for n in notes if n["start"] % 4 == 0]
        other = clip(mine["name"], 0, 16, [n | {"duration": .25} for n in held] + walk, muted=True, group=mine["id"])
        mine["notes"] = [n | {"duration": 1.25} for n in held] + walk
        tracks.insert(2, track("Bass · alternates", "bass", [other]))

    return {"yours": edited("Lead", yours), "theirs": edited("Lead", theirs),
            "both": edited("Lead", both), "conflict": edited("Bass", conflict)}


def log(tracks):
    """What `mvc log --json` prints a few minutes after the eight agents merge."""
    began = datetime.now(timezone.utc) - timedelta(minutes=16)
    # When each one saved its part and when it landed, in seconds.
    times = {"Strings": (2.25, 2.67), "Bass": (2.1, 2.82), "Bells": (2.26, 2.96), "Hats": (2.61, 3.09),
             "Harmony": (2.868, 3.2), "Lead": (2.867, 3.34), "Drums": (2.869, 3.47), "Keys": (3.43, 3.61)}
    row = lambda text, at, parents, author, names=(): {
        "id": hashlib.sha256(text.encode()).hexdigest(), "root": hashlib.sha256(text.encode()).hexdigest(),
        "author": author, "summary": text, "time": (began + timedelta(seconds=at)).isoformat(),
        "parents": [hashlib.sha256(p.encode()).hexdigest() for p in parents], "names": list(names)}
    first = tip = "Starting point"
    rows = [row(first, 0, (), {"kind": "musician"})]
    for name in (t["name"] for t in tracks):
        author = {"kind": "producer", "model": "", "thread": "", "title": name}
        wrote, landed = f"Wrote the {name.lower()}", f"Merged the {name.lower()}"
        rows += [row(wrote, times[name][0], (first,), author, (name.lower(),)),
                 row(landed, times[name][1], (tip, wrote), author, ("Main",) if name == tracks[-1]["name"] else ())]
        tip = landed
    return {"checkpoints": sorted(rows, key=lambda r: r["time"], reverse=True)}


def recording(sound, peak):
    file = io.BytesIO()
    with wave.open(file, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes((sound * peak / np.abs(sound).max() * 32767).astype("<i2").tobytes())
    return base64.b64encode(file.getvalue()).decode()


def guitar():
    """A melody played on the nylon guitar that ships with Vibe, as one recording."""
    with wave.open(str(ROOT / "src/producer/sample_catalog/guitar-e3.wav")) as source:
        rate = source.getframerate()
        raw = np.frombuffer(source.readframes(source.getnframes()), np.uint8).reshape(-1, 3).astype(np.int32)
    string = ((raw[:, 0] << 8 | raw[:, 1] << 16 | raw[:, 2] << 24) >> 8) / 2**23
    string = string[np.argmax(np.abs(string) > .01):]
    beat = 60 / 92
    out = np.zeros(int(17 * beat * RATE))
    # Pitch, start and length in eighths.
    for pitch, start, length in (
            (64, 0, 2), (67, 2, 1), (71, 3, 1), (69, 4, 2), (67, 6, 2), (66, 8, 2), (69, 10, 1), (74, 11, 1), (71, 12, 4),
            (72, 16, 2), (71, 18, 1), (67, 19, 1), (69, 20, 2), (66, 22, 2), (64, 24, 3), (59, 27, 1), (64, 28, 4)):
        speed = 2**((pitch - 52) / 12) * rate / RATE
        count = int(min(len(string) / speed - 1, (length * beat / 2 + .05) * RATE))
        tone = np.interp(np.arange(count) * speed, np.arange(len(string)), string) * (.62 if start % 4 else .74)
        fade = int(.05 * RATE)
        tone[-fade:] *= np.linspace(1, 0, fade)
        at = int(start * beat / 2 * RATE)
        out[at:at + count] += tone
    take = clip("Guitar take", 0, 16, sample=0, fade_in=.004, fade_out=.04)
    return song("Porch take", "E minor", 92, 16, [track("Guitar", "audio", [take])],
                recording(out[:int(16 * beat * RATE)], .82))


def drums():
    """Two bars played a little late, with markers that move the hits onto the beat."""
    noise = np.random.default_rng(7).normal
    beat = 60 / 96

    def kick(level):
        t = np.arange(int(.42 * RATE)) / RATE
        body = np.sin(2 * np.pi * np.cumsum(48 + 110 * np.exp(-t * 34)) / RATE) * np.exp(-t * 8.5)
        return level * (body + .25 * noise(size=len(t)) * np.exp(-t * 380))

    def snare(level):
        t = np.arange(int(.34 * RATE)) / RATE
        return level * .55 * (noise(size=len(t)) * np.exp(-t * 17) + np.sin(2 * np.pi * 188 * t) * np.exp(-t * 21))

    def hat(level):
        t = np.arange(int(.07 * RATE)) / RATE
        return level * .3 * np.diff(noise(size=len(t) + 1)) * np.exp(-t * 62)

    out = np.zeros(int(9.6 * beat * RATE))
    # The beat, the drum, its level and how many seconds late it was played.
    for at, drum, level, late in (
            (0, kick, .95, 0), (.5, hat, .5, .004), (1, snare, .8, .052), (1, hat, .6, .05), (1.5, hat, .45, .03),
            (1.75, kick, .6, .02), (2, hat, .6, 0), (2.5, kick, .9, -.012), (2.5, hat, .5, -.01), (3, snare, .85, .061),
            (3, hat, .6, .06), (3.5, hat, .5, .028), (3.75, snare, .3, .02),
            (4, kick, .95, 0), (4.5, hat, .5, .006), (5, snare, .8, .048), (5, hat, .6, .05), (5.5, hat, .45, .026),
            (5.75, kick, .62, .018), (6, hat, .6, 0), (6.5, kick, .9, -.014), (7, snare, .85, .066), (7, hat, .6, .06),
            (7.5, snare, .55, .034), (7.75, snare, .7, .02)):
        tone = drum(level)
        start = int((at * beat + late) * RATE)
        out[start:start + len(tone)] += tone
    t = np.arange(int(.12 * RATE)) / RATE
    out = np.convolve(out, np.r_[1, noise(size=len(t)) * np.exp(-t * 34) * .05])[:int(8 * beat * RATE)]
    markers = [{"source": round(at * beat + late, 4), "beat": at} for at, late in
               ((0., 0), (1., .052), (2., 0), (3., .061), (4., 0), (5., .048), (6., 0), (7., .066), (8., 0))]
    take = clip("Drum take", 0, 8, sample=0, fade_out=.02, time={"markers": markers})
    return song("Garage take", "A minor", 96, 8, [track("Drums", "audio", [take])], recording(out, .86))


def desk():
    """A song with 48 tracks."""
    names = """Kick:drums Snare:drums Snare_bottom:drums Hi-hat:drums Tom_1:drums Tom_2:drums Floor_tom:drums
        Overhead_L:drums Overhead_R:drums Room:drums Clap:drums Shaker:drums Bass_DI:bass Bass_amp:bass Sub:bass
        Guitar_L:pluck Guitar_R:pluck Acoustic:pluck Lead_guitar:pluck Slide:pluck Piano:keys Rhodes:keys Organ:keys
        Clav:keys Violin_1:pad Violin_2:pad Viola:pad Cello:pad Double_bass:pad Flute:lead Clarinet:lead Horn:lead
        Trumpet:lead Trombone:lead Sax:lead Harp:bell Lead_vocal:lead Double:lead Harmony_1:lead Harmony_2:lead
        Choir_L:pad Choir_R:pad Talkback:lead Pad:pad Arp:bell Bells:bell Vinyl:drums Sweep:pad""".split()
    pick = np.random.default_rng(11)
    tracks = []
    for name, sound in (row.replace("_", " ").split(":") for row in names):
        side = {"L": -.7, "R": .7}.get(name.split()[-1])
        # Always draw, so a new name leaves the other faders where they are.
        spread = float(pick.choice([0, 0, -.35, .35, .2, -.2]))
        tracks.append(track(name, sound, (), round(float(-3 - 9 * pick.beta(2, 2.6)), 1), side or spread))
    return song("Forty-eight", "F minor", 96, 32, tracks)


def write(folder):
    merged = night_bus()
    empty = deepcopy(merged)
    for each in empty["project"]["tracks"]:
        each["clips"] = []
    songs = {"merged": merged, "empty": empty, "guitar": guitar(), "drums": drums(), "desk": desk()} | merges(merged)
    for name, data in songs.items():
        (folder / f"{name}.vibe").write_text(json.dumps(data), encoding="utf-8")
    (folder / "log.json").write_text(json.dumps(log(merged["project"]["tracks"])), encoding="utf-8")


def capture(exe, folder, shot):
    name, view, source, settings = shot
    size, scale = (DESK, DESK_SCALE) if source == "desk" else (WINDOW, SCALE)
    picture = folder / f"{name}.png"
    env = {key: value for key, value in os.environ.items() if not key.startswith("VIBE_")}
    env.update({f"VIBE_{key}": str(folder / value if key in ("COMPARE", "HISTORY") else value)
                for key, value in settings.items()})
    if source:
        env["VIBE_SONG"] = str(folder / f"{source}.vibe" if isinstance(source, str) else source)
    with TemporaryDirectory() as home:
        env.update(USERPROFILE=home, VIBE_SCREENSHOT=str(picture), VIBE_VIEW=view, VIBE_CAPTURE_SCALE=str(scale),
                   VIBE_CAPTURE_SIZE="x".join(str(n / display_scale()) for n in size))
        config = subprocess.STARTUPINFO()
        config.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        config.wShowWindow = subprocess.SW_HIDE
        subprocess.run([exe], cwd=exe.parent, env=env, startupinfo=config, timeout=60, check=True)
    with Image.open(picture) as frame:
        if frame.size != size:
            raise ValueError(f"{name} expected {size}, got {frame.size}. Check display scaling.")
        return name, frame.convert("RGB").crop(STRIPS if source == "desk" else (0, 0, *size))


def frames(css):
    """The part of the window each figure shows, on a wide screen and on a phone."""
    wide, phone = {}, {}
    start = css.index(".stops {--x")
    media = css.index("@media(max-width:760px)", start)
    for rules, found in ((css[start:media], wide), (css[media:css.index("\n}", media)], phone)):
        for names, body in re.findall(r"^ *(\.[\w.,-]+) {(--[^}]*)}", rules, re.M):
            for name in names.split(","):
                found.setdefault(name[1:], {}).update((k, int(v)) for k, v in re.findall(r"--([xywh]):(\d+)", body))

    def part(name, *layers):
        merged = wide["stops"] | {k: v for layer in layers for k, v in layer.get(CLASSES.get(name, name), {}).items()}
        return tuple(merged[k] for k in "xywh")
    return {name: (part(name, wide), part(name, wide, phone)) for name in NAMES}


def cuts(name, css):
    """File name, crop in pixels and published width for every cut of a figure."""
    wide, phone = frames(css)[name]
    for suffix, part in (("", wide), *([("-phone", phone)] if phone != wide else [])):
        x, y, w, h = part
        box = tuple(round(n * SCALE) for n in (x, y, x + w, y + h))
        yield suffix, part, box, tuple((f"{name}{suffix}-{px}.webp", px) for px in (round(w * SMALL), box[2] - box[0]))


def picture(name, css, alt):
    """The markup for a figure. The browser picks the cut and the size it needs."""
    tags = []
    for suffix, (_, _, w, _), box, files in reversed(list(cuts(name, css))):
        width, height = box[2] - box[0], box[3] - box[1]
        sources = ", ".join(f"tour/{file} {px}w" for file, px in files)
        sizes = f"min(calc(100vw - 40px),{min(1040, round(w * SMALL))}px)"
        tags.append(f'<source media="{PHONE}" srcset="{sources}" sizes="{sizes}" width="{width}" height="{height}">' if suffix else
                    f'<img src="tour/{files[-1][0]}" srcset="{sources}" sizes="{sizes}" width="{width}" height="{height}" loading="lazy" alt="{alt}">')
    return f"<picture>{''.join(tags)}</picture>" if len(tags) > 1 else tags[0]


def files(css):
    """Everything the tour publishes."""
    return sorted([file for name in NAMES for *_, sizes in cuts(name, css) for file, _ in sizes] + ["mixer-3870.webp", "mixer-7740.webp"])


def publish(shot, image, css, out):
    save = lambda picture, file: picture.save(out / file, quality=82, method=6)
    if shot == "mixer":
        for px in (image.width // 2, image.width):
            save(image.resize((px, image.height * px // image.width), Image.LANCZOS), f"mixer-{px}.webp")
    for name in NAMES:
        if FIGURES.get(name, name) != shot:
            continue
        for *_, box, sizes in cuts(name, css):
            part = image.crop(box)
            for file, px in sizes:
                save(part if px == part.width else part.resize((px, round(part.height * px / part.width)), Image.LANCZOS), file)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path,
                        default=Path(os.environ["LOCALAPPDATA"]) / "Programs/Vibe/Vibe.exe")
    parser.add_argument("--out", type=Path, default=SITE / "tour")
    parser.add_argument("names", nargs="*", help="Only these figures")
    args = parser.parse_args()
    wanted = {FIGURES.get(name, name) for name in args.names}
    shots = [shot for shot in SHOTS if not wanted or shot[0] in wanted]
    with TemporaryDirectory() as folder, ThreadPoolExecutor(4) as pool:
        folder = Path(folder)
        write(folder)
        # Nothing is replaced until every picture is ready.
        ready = list(pool.map(lambda shot: capture(args.exe.resolve(), folder, shot), shots))
        args.out.mkdir(parents=True, exist_ok=True)
        css = (SITE / "style.css").read_text(encoding="utf-8")
        list(pool.map(lambda row: publish(*row, css, args.out), ready))
        if not args.names:
            for old in set(args.out.glob("*.webp")) - {args.out / name for name in files(css)}:
                old.unlink()
        page = SITE / "index.html"
        html = page.read_text(encoding="utf-8")
        for name in NAMES:
            # A figure's markup follows its crop, so the two can't disagree.
            html = re.sub(rf'(?:<picture>(?:(?!</picture>).)*?)?<img src="tour/{name}-\d+[.]webp"[^>]*?alt="([^"]*)">(?:</picture>)?',
                          lambda m: picture(name, css, m[1]), html)
        page.write_text(html, encoding="utf-8", newline="\n")
        print(*(f"{name} {image.size}" for name, image in ready), sep="\n")
