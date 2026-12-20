"""Rebuild Last Light and both gapless MP3s. Requires Python 3.11+, NumPy,
SciPy, ffmpeg with libmp3lame, and Vibe's Rust build prerequisites.

Run python scripts/last_light.py from this checkout. The private, throwaway CLI
in .qa loads the exact song that ships, via Vibe's native file and export code.
"""
from pathlib import Path
import base64
import io
import json
import os
import re
import shutil
import subprocess
import wave

import numpy as np
from scipy import signal

ROOT = Path(__file__).resolve().parents[1]
QA = ROOT / ".qa" / "last-light"
SITE = ROOT / "site"
QA.mkdir(parents=True, exist_ok=True)


def renderer():
    # Use the same project loader, instruments, DSP, and MIDI writer as the app.
    # Omit the UI dependencies and isolate all build output from desktop builds.
    src = QA / "src"
    src.mkdir(exist_ok=True)
    for name in ("audio", "model", "midi", "files", "plugins"):
        shutil.copy2(ROOT / "src" / (name + ".rs"), src)
    for name in ("audio", "model"):
        shutil.copytree(ROOT / "src" / name, src / name, dirs_exist_ok=True)
    manifest = (ROOT / "Cargo.toml").read_text()
    manifest = "\n".join(s for s in manifest.splitlines() if not s.startswith(
        ("getrandom =", "eframe =", "image =", "webbrowser =", "rfd =", "windows =", "winresource =", "lto =", "codegen-units =")))
    (QA / "Cargo.toml").write_text(manifest)
    shutil.copy2(ROOT / "Cargo.lock", QA / "Cargo.lock")
    (src / "main.rs").write_text("""
#![allow(dead_code, unused_imports)]
mod audio;
mod model;
mod midi;
mod files;
mod plugins;
fn main() -> anyhow::Result<()> {
    for arg in std::env::args_os().skip(1) {
        let path = std::path::PathBuf::from(arg);
        let (p, _) = files::load(&path)?;
        p.validate()?;
        audio::export(&p, &path.with_extension("wav"))?;
        midi::export(&p, &path.with_extension("mid"))?;
    }
    Ok(())
}
""")
    subprocess.run(["cargo", "build", "--release", "--target-dir", "target", "--jobs", "4"],
                   cwd=QA, check=True)
    return QA / "target" / "release" / ("vibe.exe" if os.name == "nt" else "vibe")


# Phrase timings are in quarter notes. Offset the top of the chord just behind
# the thumb, put the backbeat late and let the pickups lean forward.
SEC = 60 / 96
RATE = 24000
TAU = 2 * np.pi


def sample(data):
    """A tiny self-contained PCM source, played as pitched audio clips."""
    pcm = np.rint(31500 * data / np.max(np.abs(data))).astype("<i2")
    dest = io.BytesIO()
    with wave.open(dest, "wb") as out:
        out.setparams((pcm.shape[1], 2, RATE, 0, "NONE", ""))
        out.writeframes(pcm.tobytes())
    return base64.b64encode(dest.getvalue()).decode("ascii")


def reed():
    # A short, scooped C5. The two outside voices drift independently,
    # with a softer saw edge as the note settles and a late vibrato.
    t = np.arange(int(RATE * 1.58)) / RATE
    bend = (-0.91 * np.exp(-t * 64) + .15 * np.exp(-t * 14)
            + .115 * np.sin(TAU * 5.25 * t) * (1 - np.exp(-t * 3.4)))
    f = 523.251 * np.exp2(bend / 12)
    y = np.zeros((len(t), 2))
    for cents, phase, l, r in [(0, 0, 1, 1), (-10, 1.2, .6, .08),
                                (12, -1, .08, .6), (4, .1, .23, .26)]:
        x = phase + TAU * np.cumsum(f * np.exp2(cents / 1200)) / RATE
        for h, weight in enumerate([1, .52, .37, .26, .12, .085, .044, .021], 1):
            tone = weight * np.sin(x * h) * np.exp(-t * (.51 + .54 * h))
            y += tone[:, None] * np.array([l, r])
    # Decorrelate the upper harmonics while retaining the centre in mono.
    side = .48 * signal.sosfilt(signal.butter(2, 780, "high", fs=RATE, output="sos"),
                                np.roll(y[:, 0], 163) - np.roll(y[:, 1], 274))
    y += np.outer(side, [1, -1])
    env = np.minimum(t / .022, 1) * np.minimum((1.58 - t) / .12, 1)
    return sample(np.tanh(.7 * y) * env[:, None])


def guitar():
    # A picked C4 through a pair of diffuse rooms. One tiny original sample
    # is re-pitched per note, with the room tail baked into that one shot.
    t = np.arange(int(RATE * 1.4)) / RATE
    rng = np.random.default_rng(18)
    x = np.zeros(len(t))
    for h in range(1, 24):
        bend = h * 261.626 * (1 + .000014 * h**2)
        curve = t + .0002 * (1 - np.exp(-42 * t)) + .00009 * np.sin(TAU * 4 * t)
        shape = np.sin(h * .53) * np.cos(.28 * h) / h ** .72
        x += shape * np.sin(TAU * bend * curve) * np.exp(-t * (3.6 + .64 * h))
    x *= np.minimum(t / .002, 1)
    x += .068 * rng.normal(size=len(t)) * np.exp(-120 * t)
    out = []
    for offset in [71, 411]:
        room = rng.normal(size=len(t)) * np.exp(-5.4 * t) * np.minimum(1, 56 * t)
        room = signal.sosfilt(signal.butter(2, (360, 5400), "bandpass", fs=RATE, output="sos"), room)
        room[:offset] = 0
        wet = signal.fftconvolve(x, room)[:len(t)]
        out.append(.75 * np.roll(x, offset) + .64 * wet * np.linalg.norm(x) / np.linalg.norm(wet))
    return sample(np.column_stack(out))


def swell():
    # Air through a slowly opening band-pass with a glittering C and F halo.
    t = np.arange(RATE * 2) / RATE
    noise = np.random.default_rng(96).normal(size=(len(t), 2))
    sheen = signal.sosfilt(signal.butter(3, (1600, 8300), "bandpass", fs=RATE, output="sos"),
                           noise, axis=0)
    y = .35 * sheen
    for Hz in [523.25, 698.46, 1046.50, 1567.98, 2093.0]:
        y += .14 * np.sin(TAU * np.outer(t, [Hz * .996, Hz * 1.005]))
    return sample(y * (np.exp((t - 2) * 2.5) * np.minimum((2 - t) / .028, 1))[:, None])


def clip(name, beat, length=4, **values):
    return dict(name=name, start=beat, length=length, notes=[], muted=False, sample=None,
                offset=0, reverse=False, repeat=False, gain_db=0,
                semitones=0, fade_in=0, fade_out=0) | values


def add(track, bar, name, notes):
    rows = [dict(start=start, pitch=pitch, duration=round(min(duration, 4 - start), 4),
                 velocity=round(v, 4)) for start, pitch, duration, v in sorted(notes)]
    if rows:
        track["clips"].append(clip(name, (bar - 1) * 4, notes=rows))


def lane(track, target, points):
    track.setdefault("automation", []).append(dict(
        target=target, points=[dict(beat=b, value=v) for b, v in points]))


def score():
    tracks = []

    def track(name, sound, gain, pan, cutoff, drive=0, delay=0, space=0):
        channel = dict(name=name, sound=sound, volume_db=gain, pan=pan, mute=False,
                       solo=False, cutoff=cutoff, drive=drive, delay=delay, space=space, clips=[])
        tracks.append(channel)
        return channel

    hook = track("Sunbeam", "pluck", -10.7, -.22, 3500, .08, .24, .34)
    keys = track("Velvet", "keys", -10.3, .40, 2800, .08, .04, .31)
    halo = track("Mirage", "audio", -10.1, -.02, 4000, 0, .22, .26)
    bass = track("After hours", "bass", -6.45, 0, 1050, .185)
    kick = track("Heartbeat", "drums", -3.7, 0, 11000, .18)
    snare = track("Palms", "drums", -6.95, -.12, 6100, .08, 0, .18)
    hats = track("Sand", "drums", -11.9, .39, 12800, 0, .02, .19)
    rim = track("Spokes", "drums", -11.4, -.57, 8400, 0, .24, .28)
    pad = track("Slow bloom", "pad", -15.3, -.76, 1270, .03, .14, .37)
    echo = track("Streetlights", "bell", -12.7, .51, 4700, .01, .33, .41)
    air = track("Backwash", "audio", -16.5, 0, 11800, 0, .11, .38)
    room = track("Film grain", "audio", -10.2, -.18, 6500, .10, .135, .14)
    for bar, phrase in enumerate([
        [(0, 60), (.75, 68), (1.77, 63), (2.52, 60), (3.27, 67)],
        [(0, 61), (.76, 65), (1.78, 60), (2.76, 68), (3.54, 63)],
        [(.29, 60), (.76, 63), (1.51, 67), (2.81, 63), (3.54, 68)],
        [(.25, 63), (.77, 67), (1.54, 65), (2.75, 60), (3.51, 58)],
        [(0, 61), (.77, 65), (1.52, 60), (2.31, 56), (3.01, 65)],
        [(0, 61), (.78, 68), (1.5, 65), (2.26, 63), (3.02, 60)],
        [(0, 60), (.78, 65), (1.44, 58), (2.02, 64), (2.76, 61)],
        [(.02, 65), (.76, 60), (1.49, 63), (2.25, 68), (3.01, 60)],
    ]):
        for i, (b, pitch) in enumerate(phrase):
            length = (phrase[i + 1][0] if i < len(phrase) - 1 else 4) - b
            room["clips"].append(clip("Pick", bar * 4 + b, round(length, 3), sample=2,
                semitones=pitch - 60, gain_db=[0, -2.1, -4, -1.2, -2.3][i], fade_out=.073))

    # On the repeats the high note arrives earlier, the answer gets longer,
    # then the final phrase comes home a full octave below its peak.
    melody = [
        [(0, 72, .39, .86), (.51, 75, .17, .63), (.776, 77, .88, .92),
         (1.77, 75, .19, .56), (2.014, 72, .54, .82), (2.78, 68, .42, .70),
         (3.53, 72, .39, .69)],
        [(.268, 70, .44, .68), (.76, 68, .86, .83), (1.765, 65, .16, .51),
         (2.02, 63, .22, .62), (2.49, 65, 1., .79), (3.76, 68, .21, .58)],
        [(0, 72, .38, .84), (.505, 75, .18, .70), (.756, 77, .80, .91),
         (1.758, 80, .17, .63), (2.02, 79, .46, .84), (2.78, 75, .82, .74)],
        [(.03, 72, .18, .59), (.279, 70, .69, .80), (1.28, 67, .25, .57),
         (1.53, 65, .44, .79), (2.28, 63, 1.07, .67)],
        [(0, 65, .20, .57), (.251, 68, .39, .70), (.768, 72, .66, .87),
         (1.53, 73, .23, .66), (1.786, 72, .52, .82), (2.55, 68, .19, .56),
         (2.77, 70, .86, .85)],
        [(.03, 68, .21, .51), (.275, 72, .36, .71), (.75, 75, .79, .86),
         (1.774, 77, .57, .82), (2.50, 80, .76, .88), (3.53, 77, .18, .64),
         (3.77, 75, .19, .49)],
        [(0, 72, .39, .81), (.52, 75, .16, .6), (.746, 77, .75, .95),
         (1.77, 75, .20, .74), (2.03, 73, .39, .78), (2.50, 72, .40, .74),
         (3.04, 67, .16, .54), (3.26, 64, .48, .71)],
        [(0, 65, 1.35, .91), (1.77, 68, .41, .60), (2.29, 72, .22, .64),
         (2.54, 67, .39, .58), (3.026, 65, .89, .73)],
    ]
    for bar, notes in enumerate(melody, 1):
        add(hook, bar, ("Call", "Reply")[1 - bar % 2], notes)
        for start, pitch, length, velocity in notes:
            # The MIDI hook carries the attack. Leave air between the reed phrases.
            if velocity < .60:
                continue
            halo["clips"].append(clip("Glide", 4 * (bar - 1) + start, length,
                sample=0, semitones=pitch - 72, gain_db=round(19 * np.log10(velocity), 2),
                fade_in=.012, fade_out=min(.133, .28 * length)))
    lane(halo, "cutoff", [(0, 1690), (6, 2170), (8, 7240), (13, 4400),
                          (16, 1660), (21, 2480), (22.5, 7950), (28, 3850), (32, 820)])

    chords = [
        ("Fm9", 41, [56, 60, 63, 67]),
        ("Dbmaj9", 37, [53, 60, 63, 68]),
        ("Abmaj7/C", 36, [55, 60, 63, 68]),
        ("Eb6/9", 39, [55, 60, 65, 70]),
        ("Bbm9", 34, [53, 56, 60, 61]),
        ("Dbmaj9", 37, [53, 60, 63, 68]),
        ("C7sus", 36, [55, 58, 60, 65]),
        ("Fm9", 41, [56, 60, 63, 67]),
    ]
    for bar, (name, root, voicing) in enumerate(chords, 1):
        rows = [(0, root, 2.47 if bar != 7 else 1.86, .66 if bar < 3 else .29)]
        stabs = [(0, 1.44, .63), (1.752, .24, .38), (2.48, .95, .55)]
        if bar in [2, 4, 6]:
            stabs = [(.012, .81, .62), (1.28, .58, .48), (2.027, .26, .40), (2.76, .84, .55)]
        if bar == 7:
            stabs = [(0, 1.44, .62), (2.0, .93, .68)]
        if bar == 8:
            stabs = [(0, 2.28, .63), (2.55, 1.42, .51)]
        for start, length, velocity in stabs:
            notes = [55, 58, 61, 64] if bar == 7 and start >= 2 else voicing
            for i, pitch in enumerate(notes):
                rows.append((start + [.015, .034, .06, .083][i], pitch,
                             length - .027 * i, velocity * [1, .88, .74, .8][i]))
        add(keys, bar, name, rows)
        add(pad, bar, name, [(.08, p, 3.86 if bar != 7 else 1.66, .62)
                              for p in voicing[:3]])
    lane(pad, "volume", [(0, -24), (5, -13), (8, -20), (14, -13), (15.7, -20),
                         (16, -10), (21, -15), (23, -11), (25, -17), (29, -12), (32, -19)])

    # The long tones begin just behind each kick. Short high notes pull us
    # through the gaps instead of letting the sub fight the kick on every hit.
    for bar, notes in enumerate([
        [(3.52, 41, .37, .34)],
        [(.17, 37, 1.31, .44), (1.79, 49, .20, .33), (2.09, 37, .74, .48), (3.51, 39, .33, .43)],
        [(.13, 36, 1.31, .80), (1.65, 36, .28, .75), (2.12, 48, .29, .58),
         (2.83, 36, .45, .82), (3.51, 43, .28, .53)],
        [(.14, 39, .98, .85), (1.37, 39, .56, .74), (2.15, 46, .32, .58),
         (2.73, 39, .91, .79), (3.75, 36, .19, .43)],
        [(.15, 34, 1.33, .92)],
        [(.13, 37, .98, .87), (1.37, 37, .51, .81), (2.12, 44, .47, .66),
         (2.83, 37, .56, .74), (3.68, 49, .23, .58)],
        [(.12, 36, 1.24, .91), (1.65, 43, .27, .57), (2.13, 36, 1.05, .82)],
        [(.15, 29, 1.52, .93), (1.89, 41, .4, .53), (2.58, 29, 1.33, .75)],
    ], 1):
        add(bass, bar, "Round trip", notes)

    for bar, beats in enumerate([
        [], [0, 2.48], [0, 1.51, 2.74], [0, 1.25, 2, 2.76],
        [0], [0, 1.25, 2, 2.72, 3.52], [0, 1.52, 2], [0, 1.77],
    ], 1):
        add(kick, bar, "Pulse", [(beat, 36, .19, (.99 if beat == 0 else .82) *
                                  (.65 if bar == 2 else 1)) for beat in beats])
        back = [1.026, 3.02] if 2 < bar < 7 else {2: [3.021], 7: [1.02], 8: [1.032]}.get(bar, [])
        if bar == 5:
            back = back[1:]
        accents = []
        for beat in back:
            accents += [(beat, 38, .20, .88), (beat + .015, 39, .25, .6)]
        if bar in [3, 6]:
            accents.append((2.28, 38, .09, .17))
        if bar == 4:
            accents += [(3.536, 38, .12, .18), (3.799, 38, .14, .33)]
        if bar == 7:
            accents += [(2.50, 38, .12, .36), (2.77, 38, .12, .55)]
        add(snare, bar, "Backbeat", accents)

        pattern = ([(.009, .51), (.515, .74), (.80, .21), (1.51, .60),
                    (2.012, .46), (2.529, .67), (3.26, .22), (3.52, .71)]
                   if bar % 2 else [(.03, .32), (.514, .72), (1.284, .23),
                    (1.526, .69), (2, .61), (2.521, .76), (2.79, .29), (3.522, .67)])
        if bar == 1:
            pattern = [(2.537, .39), (3.503, .53)]
        if bar in [2, 6]:
            pattern += [(3.771, .39), (3.892, .26)]
        limit = {7: 2.7, 8: 1.7}.get(bar, 4)
        add(hats, bar, "Skate", [(t, 46 if abs(t - 3.5) < .05 and bar in [3, 5] else 42,
                                 .12, v) for t, v in pattern if t < limit])
        if bar < 8:
            add(rim, bar, "Tick", [(t, 37, .08, v) for t, v in
                ([(1.03, .56), (3.01, .76)] if bar < 3 else
                 [(.78, .39), (1.78, .74), (2.51, .52)] if bar % 2 else
                 [(.754, .66), (1.77, .35), (2.251, .28), (3.27, .71)])])

    for bar, notes in [
        (2, [(2.76, 80, .44, .42), (3.26, 75, .38, .38)]),
        (4, [(2.792, 79, .28, .68), (3.03, 77, .48, .63), (3.567, 75, .31, .66)]),
        (5, [(.26, 77, .65, .51), (1.28, 80, .50, .59), (2.03, 77, .4, .54)]),
        (6, [(.24, 73, .38, .52), (.79, 77, .62, .7), (1.78, 80, .53, .45)]),
        (7, [(.02, 84, .51, .71), (.81, 80, .69, .53), (2.1, 76, .58, .51)]),
        (8, [(.77, 84, .55, .57), (1.51, 80, .54, .61), (2.52, 75, .36, .40),
             (3.04, 77, .94, .5)]),
    ]:
        add(echo, bar, "Crossfade", notes)
    for b, gain in [(8, -1), (16, -6), (24, 0), (28, -2)]:
        air["clips"] += [clip("Inhale", b - 3.2, 3.2, sample=1, gain_db=gain),
                         clip("Exhale", b, 3.2, sample=1, gain_db=gain - 3, reverse=True)]
    lane(bass, "volume", [(0, -7.4), (8, -6.5), (15.62, -6.5), (16, -9.6), (17.5, -9.6),
                         (17.58, -60), (19.84, -60), (20, -6.4), (25, -6.4), (31.1, -6.7), (32, -10)])
    lane(echo, "pan", [(11, .68), (16, -.59), (22, .73), (30, .45), (32, -.51)])
    lane(hook, "delay", [(0, .19), (10, .15), (17, .32), (22, .18), (29, .25), (32, .54)])

    cues = [dict(start=t, text=s, lyric=False) for t, s in
            [(0, "Call"), (8, "Drop"), (16, "Answer"), (24, "Reprise"), (28, "Home")]]
    song = dict(name="Last Light", key="F minor", bpm=96, swing=0, repeat=True,
                loop_start=0, loop_end=32, master_db=0, cues=cues, tracks=tracks)
    return dict(format="vibe-project", version=3, project=song, samples=[reed(), swell(), guitar()])


def render(exe):
    full = score()
    project = full["project"]
    sketch = dict(full, project=dict(project, tracks=project["tracks"][:2]), samples=[])
    songs = {"sketch": sketch, "last-light": full}
    for name, data in songs.items():
        (QA / f"{name}.vibe").write_text(json.dumps(data, separators=(",", ":")), encoding="utf-8")
    subprocess.run([exe, "sketch.vibe", "last-light.vibe"], check=True, cwd=QA)
    peaks = []
    for name, data in songs.items():
        with wave.open(str(QA / f"{name}.wav"), "rb") as audio:
            assert audio.getparams()[:4] == (2, 2, 48000, 22 * 48000)
            raw = np.frombuffer(audio.readframes(audio.getnframes()), dtype="<i2")
            amplitude = np.max(np.abs(raw.reshape(-1, 2).astype(float)), axis=1)
            bins = np.array([chunk.max() for chunk in np.array_split(amplitude, 180)])
            peaks.append("".join(chr(65 + round(25 * x / bins.max())) for x in bins))
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", f"{name}.wav",
                        "-codec:a", "libmp3lame", "-b:a", "192k", f"{name}.mp3"], cwd=QA, check=True)
        layers = data["project"]["tracks"]
        notes = sum(len(c["notes"]) for t in layers for c in t["clips"])
        print(f"{name} · {len(layers)} tracks · {notes} notes")
    return peaks


def publish(peaks):
    player = SITE / "listen.js"
    source = player.read_text(encoding="utf-8")
    before = re.findall(r"'([A-Z]{180})'", source)
    if len(before) != len(peaks):
        raise ValueError("Missing player waveforms")
    for old, new in zip(before, peaks):
        source = source.replace(old, new, 1)
    player.write_text(source, encoding="utf-8", newline="\n")
    for name in ("last-light.vibe", "last-light.mid", "last-light.mp3", "sketch.mp3"):
        shutil.copyfile(QA / name, SITE / name)


if __name__ == "__main__":
    publish(render(renderer()))
