"""Score note models on real recordings that no training run may touch.

    python scripts/real_notes.py build .qa/real
    python scripts/real_notes.py score .qa/real .qa/listening/calibration MODEL... [--every=7] [--held-out]

The local research workspace supplies pit/whole.py, pit/look.py and pit/net.py.
Use only trusted research code and checkpoints. With --every=7 the development
split is every seventh sorted take, starting with the first. --held-out scores
the complement at the two fixed operating thresholds without a threshold sweep.

GuitarSet and Vocadito are both CC BY 4.0. People labelled them, so they are
for testing only. A note is right when its pitch is exact and its start is
within 50 ms, the usual published measure.
"""
import argparse
import cmath
import csv
import io
import json
import math
import sys
import zipfile
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

SR = 16000
BAR = 1.5  # src/dsp/transcribe.rs


def save(dest, name, raw, notes):
    x, rate = sf.read(io.BytesIO(raw), dtype='float32', always_2d=True)
    g = math.gcd(rate, SR)
    x = resample_poly(x.mean(1), SR//g, rate//g).astype('<f4')
    x.tofile(dest/(name+'.f32'))
    (dest/(name+'.txt')).write_text(f'# {SR}\n' + ''.join(
        f'{p} {a:.5f} {b:.5f}\n' for p, a, b in sorted(notes, key=lambda n: n[1])))
    return len(notes)


def guitar(root):
    dest = root/'gs'
    dest.mkdir(exist_ok=True)
    labels = zipfile.ZipFile(root/'guitarset/annotation.zip')
    audio = zipfile.ZipFile(root/'guitarset/audio_mono-mic.zip')
    files = {Path(n).name[:-8]: n for n in audio.namelist() if n.endswith('_mic.wav')}
    total = clips = 0
    for path in sorted(n for n in labels.namelist() if n.endswith('.jams')):
        base = Path(path).stem
        if base not in files:
            continue
        notes = [(round(o['value']), o['time'], o['time']+o['duration'])
                 for a in json.loads(labels.read(path))['annotations']
                 if a['namespace'] == 'note_midi' for o in a['data']]
        kind = 'solo' if base.endswith('solo') else 'comp'
        total += save(dest, f'{kind}.{base}', audio.read(files[base]), notes)
        clips += 1
    print('GuitarSet', clips, 'takes', total, 'notes')


def singers(root):
    dest = root/'voc'
    dest.mkdir(exist_ok=True)
    z = zipfile.ZipFile(root/'vocadito/vocadito.zip')
    find = {Path(n).name: n for n in z.namelist() if '__MACOSX' not in n}
    total = 0
    for i in range(1, 41):
        rows = [(float(s), 69+12*math.log2(float(f)/440), float(s)+float(d)) for s, f, d in
                csv.reader(io.StringIO(z.read(find[f'vocadito_{i}_notesA1.csv']).decode()))]
        # Singers drift from concert pitch together, so remove the shared offset.
        v = sum(cmath.exp(2j*math.pi*m)*(e-s) for s, m, e in rows)
        shift = cmath.phase(v)/2/math.pi if abs(v) > .25*sum(e-s for s, _, e in rows) else 0
        total += save(dest, f'voc.{i:02d}', z.read(find[f'vocadito_{i}.wav']),
                      [(round(m-shift), s, e) for s, m, e in rows])
    print('Vocadito 40 singers', total, 'notes')


def score(root, code, models, every=1, held_out=False):
    if every < 1 or (held_out and every == 1):
        raise ValueError("Use a positive stride, at least 2 for the held-out split")
    sys.path.insert(0, str(code/'pit'))
    import whole
    from net import match
    whole.torch.set_num_threads(4)
    sets = [(k, whole.Clips(str((root/k).resolve()), dev='cpu')) for k in ('gs', 'voc')]
    # Every nth take keeps all six players, both styles and all keys in the mix.
    for _, d in sets:
        keep = [i for i in range(len(d)) if (i % every != 0) == held_out]
        d.spans = [(d.at[i], d.at[i+1]) for i in keep]
        d.names, d.N = [d.names[i] for i in keep], [d.N[i] for i in keep]
    for path in models:
        net = whole.bring(path)
        for key, data in sets:
            heard = [whole.listen(net, data.x[a:b].to(whole.DEV))
                     for a, b in data.spans]
            groups = {'voc': None} if key == 'voc' else {
                'solo': np.array([n.startswith('solo') for n in data.names]),
                'comp': np.array([n.startswith('comp') for n in data.names]), 'gs all': None}
            for name, rows in groups.items():
                best, line = (0, 0), None
                for bar in ([BAR, 2.0] if held_out else [BAR, *np.arange(-2, 5, .5)]):
                    h, w, t, f, _ = match(data, [whole.pick(z, bar) for z in heard], rows=rows)
                    p, r = h/max(1, w), h/max(1, t)
                    fm = 2*p*r/max(1e-9, p+r)
                    best = max(best, (fm, bar))
                    if held_out or line is None:
                        line = (f'{Path(path).stem:12}{name:7} P {p:.3f} R {r:.3f} F {fm:.3f}'
                                f' missed {t-h}/{t} wrong {w-h} (nothing sounding {f})')
                    if held_out:
                        print(line, bar, flush=True)
                if not held_out:
                    print(line, f'| best F {best[0]:.3f} at {best[1]:+.1f}', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    build = commands.add_parser("build")
    build.add_argument("root", type=Path)
    evaluate = commands.add_parser("score")
    evaluate.add_argument("root", type=Path)
    evaluate.add_argument("workspace", type=Path)
    evaluate.add_argument("models", nargs="+")
    evaluate.add_argument("--every", type=int, default=1)
    evaluate.add_argument("--held-out", action="store_true")
    args = parser.parse_args()
    if args.command == "build":
        guitar(args.root)
        singers(args.root)
    else:
        score(args.root, args.workspace.resolve(), args.models, args.every, args.held_out)
