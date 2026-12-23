"""Train Vibe's compact offline Tab-autocomplete music model (src/suggest/model.bin).

Trains three small, fast neural networks on PyTorch (CUDA if available):
  1. HarmonyNet (54 -> 64 -> 64 -> 24): predicts next chord root & quality given
     the previous 3 bars' chords, key mode, phrase phase, and cadence position.
  2. MelodyNet  (56 -> 96 -> 64 -> 47): predicts melodic interval (-12..+12),
     16-step onset probabilities, duration class, and dynamic velocity curve.
  3. GrooveNet  (76 -> 96 -> 64 -> 128): predicts 4-lane x 16-step drum hit
     probabilities and human velocities across genres, tempos, and fill bars.

Writes a compact, versioned binary (magic b"VSUG", u32 version=1, f32 LE weights)
to src/suggest/model.bin (~185 KB) for <1 ms pure-Rust inference with zero deps.
"""

from pathlib import Path
import struct
import random
import math
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "src" / "suggest" / "model.bin"

SEED = 42
random.seed(SEED)
np.random.seed(SEED)
torch.manual_seed(SEED)
DEVICE = torch.device("cpu")


# ---------------------------------------------------------------------------
# 1. HarmonyNet: chord class = pc (0..11) + 12 * is_minor (0..23)
# ---------------------------------------------------------------------------
# Curated progressions as (is_minor_key, [(rel_pc, is_minor_chord), ...])
# Covers pop, R&B, neo-soul, jazz, house/techno, hip-hop/trap, rock, indie, film.
MAJOR_PROGS = [
    [(0, 0), (7, 0), (9, 1), (5, 0)],   # I - V - vi - IV
    [(9, 1), (5, 0), (0, 0), (7, 0)],   # vi - IV - I - V
    [(0, 0), (9, 1), (5, 0), (7, 0)],   # I - vi - IV - V
    [(5, 0), (7, 0), (9, 1), (0, 0)],   # IV - V - vi - I
    [(2, 1), (7, 0), (0, 0), (9, 1)],   # ii - V - I - vi
    [(0, 0), (5, 0), (9, 1), (7, 0)],   # I - IV - vi - V
    [(0, 0), (4, 1), (5, 0), (7, 0)],   # I - iii - IV - V
    [(5, 0), (0, 0), (7, 0), (9, 1)],   # IV - I - V - vi
    [(0, 0), (5, 0), (0, 0), (7, 0)],   # I - IV - I - V
    [(7, 0), (9, 1), (5, 0), (0, 0)],   # V - vi - IV - I
    [(0, 0), (4, 0), (9, 1), (5, 0)],   # I - III7 - vi - IV (Creep / pop lift)
    [(0, 0), (5, 0), (5, 1), (0, 0)],   # I - IV - iv - I (plagal minor)
    [(0, 0), (10, 0), (5, 0), (0, 0)],  # I - bVII - IV - I (mixolydian rock)
    [(5, 0), (4, 1), (2, 1), (0, 0)],   # IV - iii - ii - I (stepwise descent)
    [(0, 0), (2, 1), (4, 1), (5, 0)],   # I - ii - iii - IV (stepwise ascent)
    [(2, 1), (7, 0), (4, 1), (9, 1)],   # ii - V - iii - vi (jazz turnaround)
    [(0, 0), (9, 1), (2, 1), (7, 0)],   # I - vi - ii - V (rhythm changes)
    [(5, 0), (7, 0), (4, 1), (9, 1)],   # IV - V - iii - vi (J-pop / royal road)
    [(0, 0), (7, 0), (2, 1), (5, 0)],   # I - V - ii - IV
    [(9, 1), (4, 1), (5, 0), (0, 0)],   # vi - iii - IV - I
    [(0, 0), (5, 0), (2, 1), (7, 0)],   # I - IV - ii - V
    [(5, 0), (5, 1), (0, 0), (9, 1)],   # IV - iv - I - vi
    [(2, 1), (5, 0), (0, 0), (7, 0)],   # ii - IV - I - V
    [(0, 0), (7, 0), (9, 1), (4, 1), (5, 0), (0, 0), (5, 0), (7, 0)],  # Canon 8-bar
    [(0, 0), (9, 1), (5, 0), (7, 0), (4, 1), (9, 1), (2, 1), (7, 0)],  # 8-bar ballad
    [(5, 0), (7, 0), (9, 1), (4, 1), (5, 0), (7, 0), (0, 0), (0, 0)],  # 8-bar chorus
]

MINOR_PROGS = [
    [(0, 1), (8, 0), (3, 0), (10, 0)],  # i - bVI - bIII - bVII
    [(0, 1), (8, 0), (10, 0), (7, 1)],  # i - bVI - bVII - v
    [(0, 1), (8, 0), (10, 0), (7, 0)],  # i - bVI - bVII - V
    [(0, 1), (5, 1), (8, 0), (7, 0)],   # i - iv - bVI - V
    [(0, 1), (10, 0), (8, 0), (10, 0)], # i - bVII - bVI - bVII (Andalusian / EDM)
    [(0, 1), (10, 0), (8, 0), (7, 0)],  # i - bVII - bVI - V (Andalusian cadence)
    [(8, 0), (10, 0), (0, 1), (3, 0)],  # bVI - bVII - i - bIII
    [(0, 1), (5, 1), (10, 0), (3, 0)],  # i - iv - bVII - bIII
    [(0, 1), (3, 0), (10, 0), (5, 1)],  # i - bIII - bVII - iv
    [(5, 1), (0, 1), (10, 0), (8, 0)],  # iv - i - bVII - bVI
    [(0, 1), (7, 1), (8, 0), (5, 1)],   # i - v - bVI - iv
    [(10, 0), (8, 0), (0, 1), (0, 1)],  # bVII - bVI - i - i
    [(0, 1), (8, 0), (5, 1), (7, 0)],   # i - bVI - iv - V
    [(0, 1), (5, 1), (0, 1), (7, 0)],   # i - iv - i - V
    [(0, 1), (3, 0), (8, 0), (10, 0)],  # i - bIII - bVI - bVII
    [(8, 0), (5, 1), (0, 1), (10, 0)],  # bVI - iv - i - bVII (dark house / techno)
    [(0, 1), (0, 1), (8, 0), (7, 0)],   # i - i - bVI - V (trap / drill)
    [(0, 1), (10, 0), (5, 1), (8, 0)],  # i - bVII - iv - bVI
    [(2, 1), (7, 0), (0, 1), (8, 0)],   # ii - V - i - bVI (neo-soul minor)
    [(0, 1), (5, 1), (10, 0), (3, 0), (8, 0), (2, 1), (7, 0), (0, 1)], # 8-bar circle
    [(0, 1), (8, 0), (3, 0), (10, 0), (0, 1), (8, 0), (5, 1), (7, 0)], # 8-bar anthem
]


def chord_class(pc: int, is_min: int) -> int:
    return (pc % 12) + (12 if is_min else 0)


def harmony_features(prev3, is_minor_key: int, bar_idx: int, closes_phrase: int):
    x = np.zeros(54, dtype=np.float32)
    # 3 previous chords: each 12-dim chroma + 2-dim quality (major/minor) = 14
    for slot, ch in enumerate(prev3):
        if ch is not None:
            pc, is_min = ch
            base = slot * 14
            x[base + (pc % 12)] = 1.0
            x[base + ((pc + (3 if is_min else 4)) % 12)] = 0.6
            x[base + ((pc + 7) % 12)] = 0.6
            x[base + 12] = 0.0 if is_min else 1.0
            x[base + 13] = 1.0 if is_min else 0.0
    x[42] = 1.0 if not is_minor_key else 0.0
    x[43] = 1.0 if is_minor_key else 0.0
    x[44 + (bar_idx % 4)] = 1.0
    x[48] = 1.0 if (bar_idx % 8) >= 4 else 0.0
    x[49] = float(closes_phrase)
    # Harmonic movement features
    if prev3[2] is not None and prev3[1] is not None:
        diff = (prev3[2][0] - prev3[1][0]) % 12
        x[50] = 1.0 if diff == 0 else 0.0
        x[51] = 1.0 if diff in (5, 7) else 0.0
        x[52] = 1.0 if diff in (1, 2, 10, 11) else 0.0
        x[53] = 1.0 if prev3[2][0] in (7, 10) else 0.0
    return x


def build_harmony_dataset():
    xs, ys = [], []
    for is_min_key, progs in [(0, MAJOR_PROGS), (1, MINOR_PROGS)]:
        for prog in progs:
            n = len(prog)
            # Tile 2 cycles so transitions across phrase boundaries are learned too
            seq = prog + prog
            for start_offset in range(n):
                for i in range(1, len(seq)):
                    prev3 = [
                        seq[i - 3] if i >= 3 else None,
                        seq[i - 2] if i >= 2 else None,
                        seq[i - 1],
                    ]
                    bar_idx = (start_offset + i) % 8
                    closes = 1 if (bar_idx % 4) == 3 else 0
                    xs.append(harmony_features(prev3, is_min_key, bar_idx, closes))
                    ys.append(chord_class(*seq[i]))
                    # Also train partial-history examples (only 1 or 2 chords known)
                    if i >= 2:
                        xs.append(harmony_features([None, seq[i - 2], seq[i - 1]], is_min_key, bar_idx, closes))
                        ys.append(chord_class(*seq[i]))
                    xs.append(harmony_features([None, None, seq[i - 1]], is_min_key, bar_idx, closes))
                    ys.append(chord_class(*seq[i]))
    return np.stack(xs), np.array(ys, dtype=np.int64)


class HarmonyNet(nn.Module):
    def __init__(self):
        super().__init__()
        self.fc1 = nn.Linear(54, 64)
        self.fc2 = nn.Linear(64, 64)
        self.fc3 = nn.Linear(64, 24)

    def forward(self, x):
        h = F.gelu(self.fc1(x))
        h = F.gelu(self.fc2(h))
        return self.fc3(h)


# ---------------------------------------------------------------------------
# 2. MelodyNet: predicts onset profile (16), interval class (25: -12..+12),
#    duration class (5), and velocity (1) -> 47 outputs from 56 inputs.
# ---------------------------------------------------------------------------
RHYTHM_MOTIFS = {
    # role 0: Lead / Melody
    0: [
        [0, 2, 4, 6, 8, 12],
        [0, 3, 6, 8, 10, 14],
        [0, 4, 6, 8, 12, 14],
        [2, 4, 8, 10, 12],
        [0, 2, 6, 8, 12],
        [0, 4, 7, 10, 12],
        [0, 3, 4, 8, 11, 12],
        [0, 2, 4, 8, 10, 14],
        [0, 6, 8, 14],
        [0, 4, 8, 12],
    ],
    # role 1: Bass
    1: [
        [0, 6, 8, 14],
        [0, 3, 6, 8, 11, 14],
        [0, 4, 8, 12],
        [0, 2, 6, 10, 12],
        [0, 3, 8, 10, 14],
        [0, 4, 6, 10, 12, 14],
        [0, 8, 12],
        [0, 6, 10, 14],
    ],
    # role 2: Keys / Chords
    2: [
        [0, 6, 12],
        [0, 4, 8, 12],
        [0, 3, 6, 10, 14],
        [2, 6, 10, 14],
        [0, 8],
        [0, 6, 8, 14],
    ],
    # role 3: Pluck / Arp
    3: [
        [0, 2, 4, 6, 8, 10, 12, 14],
        [0, 3, 6, 9, 12, 14],
        [0, 2, 6, 8, 10, 14],
        [0, 4, 6, 8, 12, 14],
        [0, 2, 4, 8, 10, 12],
    ],
}


def chord_chroma(pc: int, is_min: int):
    v = np.zeros(12, dtype=np.float32)
    v[pc % 12] = 1.0
    v[(pc + (3 if is_min else 4)) % 12] = 0.85
    v[(pc + 7) % 12] = 0.85
    v[(pc + (10 if is_min else 11)) % 12] = 0.45
    return v


def build_melody_dataset():
    xs, y_onset, y_int, y_dur, y_vel = [], [], [], [], []
    major_scale = [0, 2, 4, 5, 7, 9, 11]
    minor_scale = [0, 2, 3, 5, 7, 8, 10]
    for _ in range(18000):
        is_min_key = random.randint(0, 1)
        scale = minor_scale if is_min_key else major_scale
        prog = random.choice(MINOR_PROGS if is_min_key else MAJOR_PROGS)
        role = random.randint(0, 3)
        bar_idx = random.randint(0, len(prog) - 1)
        closes = 1 if (bar_idx % 4) == 3 else 0
        cur_ch = prog[bar_idx]
        nxt_ch = prog[(bar_idx + 1) % len(prog)]
        prev_motif = random.choice(RHYTHM_MOTIFS[role])
        prev_vec = np.zeros(16, dtype=np.float32)
        for s in prev_motif:
            prev_vec[s] = 1.0

        # Target rhythm: musical answer/variation of previous bar
        tgt_vec = prev_vec.copy()
        if closes:
            # Cadence bar breathes at the end
            tgt_vec[12:] *= 0.35
            tgt_vec[0] = 1.0
            if role == 0:
                tgt_vec[8] = max(tgt_vec[8], 0.85)
        else:
            # Subtle syncopation shift on 1 step
            if random.random() < 0.45:
                s = random.choice([2, 6, 10, 14])
                tgt_vec[s] = 1.0 - tgt_vec[s] * 0.5

        # Melodic contour & chord-tone gravity
        reg = random.uniform(0.2, 0.8)  # 0=low, 1=high in comfortable range
        last_ints = [random.choice([-5, -3, -2, -1, 0, 1, 2, 3, 5]) for _ in range(4)]
        # Natural melodic motion: arch / reverse after leap / resolve to chord tone on cadence
        last_step = last_ints[-1]
        if role == 1:  # Bass: root/fifth/octave/approach
            if closes:
                target_int = (nxt_ch[0] - cur_ch[0]) % 12
                if target_int > 6:
                    target_int -= 12
                target_int = max(-7, min(7, target_int))
            else:
                target_int = random.choice([0, 0, 0, 5, 7, -5, 12, -12, 2, -2])
        elif role == 3:  # Pluck/Arp: chord-tone leaps
            direction = -1 if reg > 0.65 else (1 if reg < 0.35 else random.choice([-1, 1]))
            target_int = direction * random.choice([3, 4, 5, 7])
        else:
            # Stepwise preference, gap-fill after big leap, cadence resolves by step
            if abs(last_step) >= 5:
                target_int = -int(math.copysign(random.choice([1, 2]), last_step))
            elif closes:
                target_int = random.choice([-2, -1, 0, 1, 2])
            elif reg > 0.72:
                target_int = random.choice([-3, -2, -2, -1, 0])
            elif reg < 0.28:
                target_int = random.choice([0, 1, 2, 2, 3])
            else:
                target_int = random.choice([-4, -3, -2, -2, -1, 0, 1, 2, 2, 3, 4, 5])

        # Duration class: 0=16th, 1=8th, 2=dotted-8th, 3=quarter, 4=half
        density = prev_vec.sum()
        if closes and role in (0, 2):
            dur_cls = 4
        elif role == 2:
            dur_cls = random.choice([3, 4])
        elif role == 3:
            dur_cls = random.choice([0, 1])
        elif density >= 7:
            dur_cls = random.choice([0, 1])
        elif density >= 5:
            dur_cls = random.choice([1, 2])
        else:
            dur_cls = random.choice([2, 3])

        vel = 0.78 + (0.08 if closes else 0.0) + (0.05 if role == 1 else 0.0) - (0.06 if density >= 8 else 0.0)
        vel = float(np.clip(vel + random.uniform(-0.04, 0.04), 0.45, 0.96))

        feat = np.zeros(56, dtype=np.float32)
        feat[0:12] = chord_chroma(*cur_ch)
        feat[12:24] = chord_chroma(*nxt_ch)
        feat[24:40] = prev_vec
        for k, iv in enumerate(last_ints):
            feat[40 + k] = np.clip(iv / 12.0, -1.0, 1.0)
        feat[44] = reg
        feat[45] = float(is_min_key)
        feat[46 + (bar_idx % 4)] = 1.0
        feat[50] = float(closes)
        feat[51 + role] = 1.0
        feat[55] = density / 16.0

        xs.append(feat)
        y_onset.append(tgt_vec)
        y_int.append(int(np.clip(target_int + 12, 0, 24)))
        y_dur.append(dur_cls)
        y_vel.append(vel)

    return (
        np.stack(xs),
        np.stack(y_onset),
        np.array(y_int, dtype=np.int64),
        np.array(y_dur, dtype=np.int64),
        np.array(y_vel, dtype=np.float32),
    )


class MelodyNet(nn.Module):
    def __init__(self):
        super().__init__()
        self.fc1 = nn.Linear(56, 96)
        self.fc2 = nn.Linear(96, 64)
        self.fc3 = nn.Linear(64, 47)  # 16 onsets + 25 intervals + 5 durations + 1 velocity

    def forward(self, x):
        h = F.gelu(self.fc1(x))
        h = F.gelu(self.fc2(h))
        return self.fc3(h)


# ---------------------------------------------------------------------------
# 3. GrooveNet: 4 drum lanes (Kick=0, Snare/Clap=1, Hat=2, Perc/OpenHat=3)
#    x 16 steps -> 64 hit logits + 64 velocities = 128 outputs from 76 inputs.
# ---------------------------------------------------------------------------
# Patterns: (tempo_bucket 0..3, kick_steps, snare_steps, hat_steps, open_perc_steps)
# tempo_bucket: 0=<95 (hiphop/lofi/rnb), 1=95..118 (pop/funk/rock), 2=118..140 (house/techno/trap), 3=>140 (dnb/fast)
GROOVES = [
    # House / Techno (4 on the floor)
    (2, [0, 4, 8, 12], [4, 12], [2, 6, 10, 14], [2, 10]),
    (2, [0, 4, 8, 12], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [2, 6, 10, 14]),
    (2, [0, 4, 8, 12, 15], [4, 12], [2, 6, 10, 14], [14]),
    (2, [0, 4, 8, 12], [4, 12], [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14], [6, 14]),
    # Trap / Modern Hip-Hop
    (2, [0, 7, 10], [8], [0, 2, 4, 6, 8, 10, 12, 14], [14]),
    (2, [0, 3, 10, 14], [8], [0, 2, 4, 5, 6, 8, 10, 12, 13, 14, 15], [6]),
    (0, [0, 6, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [14]),
    # Boom-Bap / Lo-Fi / R&B
    (0, [0, 7, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [6, 14]),
    (0, [0, 3, 8, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [10]),
    (0, [0, 6, 9], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [2, 14]),
    (0, [0, 10], [4, 12], [0, 4, 8, 12], [6, 14]),
    # Funk / Pop / Disco
    (1, [0, 6, 8, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [14]),
    (1, [0, 3, 6, 10], [4, 12], [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14], [6, 14]),
    (1, [0, 4, 8, 12], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [2, 6, 10, 14]),
    (1, [0, 8, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [14]),
    # Rock / Indie
    (1, [0, 8], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [14]),
    (1, [0, 6, 8], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [6]),
    (1, [0, 3, 8, 11], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], []),
    # Reggaeton / Afrobeats / Dancehall
    (1, [0, 4, 8, 12], [3, 6, 11, 14], [0, 2, 4, 6, 8, 10, 12, 14], [6, 14]),
    (1, [0, 6, 10, 12], [4, 12], [0, 3, 6, 8, 11, 14], [14]),
    # DnB / Breakbeat / Garage
    (3, [0, 10], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [6, 14]),
    (3, [0, 10, 14], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14], [2, 10]),
    (2, [0, 6, 10], [4, 12], [2, 6, 10, 14], [3, 11]),
]


def groove_grid(k, s, h, p):
    g = np.zeros((4, 16), dtype=np.float32)
    v = np.zeros((4, 16), dtype=np.float32)
    for st in k:
        g[0, st] = 1.0
        v[0, st] = 0.92 if st in (0, 8) else 0.80
    for st in s:
        g[1, st] = 1.0
        v[1, st] = 0.90 if st in (4, 12, 8) else 0.72
    for st in h:
        g[2, st] = 1.0
        v[2, st] = 0.74 if st % 4 == 0 else (0.62 if st % 2 == 0 else 0.44)
    for st in p:
        g[3, st] = 1.0
        v[3, st] = 0.68
    return g, v


def build_groove_dataset():
    xs, y_hit, y_vel = [], [], []
    for _ in range(18000):
        tb, k, s, h, p = random.choice(GROOVES)
        full_g, full_v = groove_grid(k, s, h, p)

        # Input can be full previous bar OR partial sketch (e.g. only kick, or kick+snare)
        in_g = full_g.copy()
        sketch = random.random()
        if sketch < 0.25:
            # Only kick (or kick + snare) written so far -> model completes full kit!
            in_g[2:] = 0.0
            if random.random() < 0.4:
                in_g[1] = 0.0
        elif sketch < 0.45:
            # Only first half of bar written
            in_g[:, 8:] = 0.0

        bar_in_phrase = random.randint(0, 3)
        style = random.randint(0, 3)  # 0=Plain, 1=Fill, 2=Build, 3=Syncopated
        is_fill = 1 if (style == 1 and bar_in_phrase == 3) else 0

        tgt_g, tgt_v = full_g.copy(), full_v.copy()
        if is_fill:
            # Authentic bar-4 fill on beats 3-4
            tgt_g[2, 12:] = 0.0
            tgt_v[2, 12:] = 0.0
            for st, vel in [(12, 0.78), (14, 0.86), (15, 0.94)]:
                tgt_g[1, st] = 1.0
                tgt_v[1, st] = vel
            tgt_g[0, 14] = 0.0
            tgt_v[0, 14] = 0.0
        elif style == 2:
            # Build: energetic 8th/16th drive
            for st in range(8, 16, 2):
                tgt_g[1, st] = 1.0
                tgt_v[1, st] = 0.60 + 0.04 * (st - 8)
            for st in range(0, 16, 2):
                tgt_g[2, st] = 1.0
                tgt_v[2, st] = max(tgt_v[2, st], 0.65)
        elif style == 3:
            # Syncopated pocket: add subtle ghost snare + extra off-beat kick
            if tgt_g[1, 7] == 0:
                tgt_g[1, 7] = 1.0
                tgt_v[1, 7] = 0.42
            if tgt_g[1, 15] == 0 and random.random() < 0.5:
                tgt_g[1, 15] = 1.0
                tgt_v[1, 15] = 0.46
            if tgt_g[0, 14] == 0 and tb != 2:
                tgt_g[0, 14] = 1.0
                tgt_v[0, 14] = 0.74

        feat = np.zeros(76, dtype=np.float32)
        feat[0:64] = in_g.reshape(-1)
        feat[64 + tb] = 1.0
        feat[68 + bar_in_phrase] = 1.0
        feat[72 + style] = 1.0

        xs.append(feat)
        y_hit.append(tgt_g.reshape(-1))
        y_vel.append(tgt_v.reshape(-1))

    return np.stack(xs), np.stack(y_hit), np.stack(y_vel)


class GrooveNet(nn.Module):
    def __init__(self):
        super().__init__()
        self.fc1 = nn.Linear(76, 96)
        self.fc2 = nn.Linear(96, 64)
        self.fc3 = nn.Linear(64, 128)  # 64 hit logits + 64 velocities

    def forward(self, x):
        h = F.gelu(self.fc1(x))
        h = F.gelu(self.fc2(h))
        return self.fc3(h)


def train_harmony():
    x_np, y_np = build_harmony_dataset()
    x = torch.from_numpy(x_np).to(DEVICE)
    y = torch.from_numpy(y_np).to(DEVICE)
    model = HarmonyNet().to(DEVICE)
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=1e-4)
    for epoch in range(280):
        opt.zero_grad()
        logits = model(x)
        loss = F.cross_entropy(logits, y, label_smoothing=0.05)
        loss.backward()
        opt.step()
    with torch.no_grad():
        top1 = (model(x).argmax(dim=-1) == y).float().mean().item()
        top3 = (model(x).topk(3, dim=-1).indices == y.unsqueeze(-1)).any(dim=-1).float().mean().item()
    print(f"HarmonyNet: samples={len(y)} loss={loss.item():.4f} top1={top1:.3f} top3={top3:.3f}")
    return model.cpu()


def train_melody():
    x_np, yo_np, yi_np, yd_np, yv_np = build_melody_dataset()
    x = torch.from_numpy(x_np).to(DEVICE)
    yo = torch.from_numpy(yo_np).to(DEVICE)
    yi = torch.from_numpy(yi_np).to(DEVICE)
    yd = torch.from_numpy(yd_np).to(DEVICE)
    yv = torch.from_numpy(yv_np).to(DEVICE)
    model = MelodyNet().to(DEVICE)
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=1e-4)
    bs = 512
    for epoch in range(45):
        perm = torch.randperm(len(x), device=DEVICE)
        for i in range(0, len(x), bs):
            idx = perm[i : i + bs]
            opt.zero_grad()
            out = model(x[idx])
            lo = F.binary_cross_entropy_with_logits(out[:, :16], yo[idx])
            li = F.cross_entropy(out[:, 16:41], yi[idx], label_smoothing=0.04)
            ld = F.cross_entropy(out[:, 41:46], yd[idx])
            lv = F.mse_loss(torch.sigmoid(out[:, 46]), yv[idx])
            loss = lo * 2.0 + li + ld + lv * 2.0
            loss.backward()
            opt.step()
    with torch.no_grad():
        out = model(x[:2048])
        o_acc = ((torch.sigmoid(out[:, :16]) > 0.5) == (yo[:2048] > 0.5)).float().mean().item()
        d_acc = (out[:, 41:46].argmax(dim=-1) == yd[:2048]).float().mean().item()
    print(f"MelodyNet:  samples={len(x)} loss={loss.item():.4f} onset_acc={o_acc:.3f} dur_acc={d_acc:.3f}")
    return model.cpu()


def train_groove():
    x_np, yh_np, yv_np = build_groove_dataset()
    x = torch.from_numpy(x_np).to(DEVICE)
    yh = torch.from_numpy(yh_np).to(DEVICE)
    yv = torch.from_numpy(yv_np).to(DEVICE)
    model = GrooveNet().to(DEVICE)
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=1e-4)
    bs = 512
    for epoch in range(45):
        perm = torch.randperm(len(x), device=DEVICE)
        for i in range(0, len(x), bs):
            idx = perm[i : i + bs]
            opt.zero_grad()
            out = model(x[idx])
            lh = F.binary_cross_entropy_with_logits(out[:, :64], yh[idx])
            mask = yh[idx] > 0.5
            lv = F.mse_loss(torch.sigmoid(out[:, 64:])[mask], yv[idx][mask])
            loss = lh * 2.5 + lv * 2.0
            loss.backward()
            opt.step()
    with torch.no_grad():
        out = model(x[:2048])
        h_acc = ((torch.sigmoid(out[:, :64]) > 0.5) == (yh[:2048] > 0.5)).float().mean().item()
    print(f"GrooveNet:  samples={len(x)} loss={loss.item():.4f} hit_acc={h_acc:.3f}")
    return model.cpu()


def write_linear(buf: bytearray, layer: nn.Linear):
    w = layer.weight.detach().numpy().astype("<f4")  # [out, in]
    b = layer.bias.detach().numpy().astype("<f4")    # [out]
    buf.extend(w.tobytes())
    buf.extend(b.tobytes())


def main():
    print(f"Training on {DEVICE}...")
    harmony = train_harmony()
    melody = train_melody()
    groove = train_groove()

    buf = bytearray()
    buf.extend(b"VSUG")
    buf.extend(struct.pack("<I", 1))
    for net in (harmony, melody, groove):
        write_linear(buf, net.fc1)
        write_linear(buf, net.fc2)
        write_linear(buf, net.fc3)

    OUT.write_bytes(buf)
    print(f"Wrote {OUT} ({len(buf):,} bytes)")


if __name__ == "__main__":
    main()
