//! Read chords from the song and predict where the progression goes next.
use super::*;

/// A diatonic major or natural minor key.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scale {
    root: u8,
    steps: [u8; 7],
    minor: bool,
}

impl Scale {
    pub fn parse(key: &str) -> Option<Self> {
        let key = key
            .trim()
            .to_lowercase()
            .replace('♭', "b")
            .replace('♯', "#");
        let mut chars = key.chars();
        let mut root = match chars.next()? {
            'c' => 0,
            'd' => 2,
            'e' => 4,
            'f' => 5,
            'g' => 7,
            'a' => 9,
            'b' => 11,
            _ => return None,
        };
        let mut mode = chars.as_str();
        if let Some(rest) = mode.strip_prefix('#') {
            root += 1;
            mode = rest;
        } else if let Some(rest) = mode.strip_prefix('b') {
            root += 11;
            mode = rest;
        }
        let (steps, minor) = match mode.trim() {
            "" | "major" | "maj" => ([0, 2, 4, 5, 7, 9, 11], false),
            "minor" | "min" | "m" => ([0, 2, 3, 5, 7, 8, 10], true),
            _ => return None,
        };
        Some(Self {
            root: root % 12,
            steps,
            minor,
        })
    }
    pub fn degree(&self, pc: u8) -> Option<usize> {
        let pc = (pc % 12 + 12 - self.root) % 12;
        self.steps.iter().position(|&s| s == pc)
    }
    fn tone(&self, degree: usize) -> u8 {
        (self.root + self.steps[degree % 7]) % 12
    }
    pub fn chord(&self, degree: usize, seventh: bool) -> Chord {
        let root = self.tone(degree);
        let above = |k| (self.tone(degree + k) + 12 - root) % 12;
        Chord {
            root,
            third: above(2),
            fifth: above(4),
            seventh: seventh.then(|| above(6)),
        }
    }
    /// The closest scale tone, preferring the lower one on a tie.
    pub fn snap(&self, pitch: i32) -> i32 {
        [0, -1, 1]
            .into_iter()
            .map(|d| pitch + d)
            .find(|p| self.degree(p.rem_euclid(12) as u8).is_some())
            .unwrap_or(pitch)
    }
    /// Move by scale steps. Chromatic notes start from their neighbour.
    pub fn step(&self, pitch: i32, by: i32) -> i32 {
        let mut p = self.snap(pitch);
        for _ in 0..by.abs() {
            p += by.signum();
            while self.degree(p.rem_euclid(12) as u8).is_none() {
                p += by.signum();
            }
        }
        p
    }
    /// Scale steps from one pitch to another.
    pub fn distance(&self, from: i32, to: i32) -> i32 {
        let index = |p: i32| {
            let p = self.snap(p) - i32::from(self.root);
            p.div_euclid(12) * 7
                + self
                    .steps
                    .iter()
                    .position(|&s| i32::from(s) == p.rem_euclid(12))
                    .unwrap_or(0) as i32
        };
        index(to) - index(from)
    }
    fn flats(&self) -> bool {
        // Relative major on the flat side of the circle of fifths.
        let major = if self.minor { self.root + 3 } else { self.root } % 12;
        matches!(major, 1 | 3 | 5 | 8 | 10)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chord {
    pub root: u8,
    pub third: u8,
    pub fifth: u8,
    pub seventh: Option<u8>,
}

impl Chord {
    /// Root, third, fifth and, when it has one, seventh as pitch classes.
    pub fn tones(&self) -> impl Iterator<Item = u8> + use<> {
        let root = self.root;
        [Some(0), Some(self.third), Some(self.fifth), self.seventh]
            .into_iter()
            .flatten()
            .map(move |i| (root + i) % 12)
    }
    fn same(&self, other: &Self) -> bool {
        self.root == other.root && self.third == other.third
    }
    /// The closest chord tone to a pitch.
    pub fn nearest(&self, pitch: i32) -> i32 {
        (0..7)
            .flat_map(|d| [pitch - d, pitch + d])
            .find(|p| self.tones().any(|t| i32::from(t) == p.rem_euclid(12)))
            .unwrap_or(pitch)
    }
    pub fn name(&self, scale: Option<Scale>) -> String {
        let names = if scale.is_some_and(|s| s.flats()) {
            [
                "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
            ]
        } else {
            [
                "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
            ]
        };
        let quality = match (self.third, self.fifth, self.seventh) {
            (3, 6, _) => "dim",
            (3, _, Some(_)) => "m7",
            (3, ..) => "m",
            (_, _, Some(11)) => "maj7",
            (_, _, Some(_)) => "7",
            _ => "",
        };
        format!("{}{quality}", names[self.root as usize % 12])
    }
}

/// Put a pitch near `around`, in the octave that moves it least.
pub(super) fn place(pc: u8, around: i32) -> i32 {
    let d = (i32::from(pc) - around).rem_euclid(12);
    around + if d > 6 { d - 12 } else { d }
}

fn detect(w: &[f32; 12], bass: Option<u8>, scale: Option<Scale>) -> Option<Chord> {
    let total: f32 = w.iter().sum();
    if total <= 0. {
        return None;
    }
    let mut best = None;
    let mut high = 0.35;
    for root in 0..12_u8 {
        let at = |i: u8| w[(root + i) as usize % 12] / total;
        for (third, fifth) in [(4, 7), (3, 7), (3, 6)] {
            let seventh = if at(10) >= at(11) { 10 } else { 11 };
            let core = at(0) + at(third) + at(fifth);
            let mut score = core + at(seventh) * 0.6 - (1. - core - at(seventh)) * 0.6;
            if at(0) == 0. {
                score -= 0.4;
            }
            if bass == Some(root) {
                // A full triad over its own root beats a chord that only shares notes.
                score += if at(fifth) > 0.03 { 0.45 } else { 0.25 };
            }
            let chord = Chord {
                root,
                third,
                fifth,
                seventh: (at(seventh) > 0.06).then_some(seventh),
            };
            if scale.is_some_and(|s| chord.tones().all(|t| s.degree(t).is_some())) {
                score += 0.12;
            }
            if score > high + 1e-4 {
                high = score;
                best = Some(chord);
            }
        }
    }
    best
}

/// One chord per song bar, from every audible pitched track.
pub(super) fn chords(p: &Project, bars: usize, skip: Option<usize>) -> Vec<Option<Chord>> {
    let mut seen = vec![([0_f32; 12], None::<u8>); bars];
    for (i, t) in p.tracks.iter().enumerate() {
        if t.mute || t.disabled || Some(i) == skip || matches!(t.sound, Sound::Drums | Sound::Audio)
        {
            continue;
        }
        for c in t.clips.iter().filter(|c| !c.muted) {
            for n in c.notes.iter().filter(|n| n.start < c.length) {
                let start = c.start + n.start;
                let end = (start + n.duration).min(c.end());
                for b in p.meter.bar_at(start)..=p.meter.bar_before(end) {
                    let Some((weights, bass)) = seen.get_mut(b as usize - 1) else {
                        break;
                    };
                    let from = p.meter.bar_start(b);
                    let held = end.min(p.meter.bar_end(b)) - start.max(from);
                    // Ignore a tail that only just crosses the bar line.
                    if held < 0.2 && start < from {
                        continue;
                    }
                    weights[n.pitch as usize % 12] += held.max(0.1) * n.velocity.max(0.1)
                        + if start - from < 0.5 { 0.3 } else { 0. };
                    *bass = Some(bass.map_or(n.pitch, |b| b.min(n.pitch)));
                }
            }
        }
    }
    seen.iter()
        .enumerate()
        .map(|(b, (w, bass))| {
            let key = Scale::parse(p.key_at(p.meter.bar_start(b as u32 + 1)));
            detect(w, bass.map(|b| b % 12), key)
        })
        .collect()
}

const MAJOR: [[usize; 4]; 10] = [
    [0, 4, 5, 3],
    [5, 3, 0, 4],
    [0, 5, 3, 4],
    [3, 4, 5, 0],
    [1, 4, 0, 5],
    [0, 3, 5, 4],
    [0, 2, 3, 4],
    [3, 0, 4, 5],
    [0, 3, 0, 4],
    [4, 5, 3, 0],
];
const MINOR: [[usize; 4]; 11] = [
    [0, 5, 2, 6],
    [0, 5, 6, 4],
    [0, 3, 5, 4],
    [0, 6, 5, 6],
    [5, 6, 0, 2],
    [0, 3, 6, 2],
    [0, 2, 6, 3],
    [3, 0, 5, 6],
    [0, 4, 5, 3],
    [6, 5, 0, 0],
    [0, 5, 3, 4],
];

/// Fill the chords that are not known yet. Written harmony always wins. Then
/// prefer what followed the same chords earlier in this song, then a common
/// progression that starts the way this phrase does, then a loop.
pub(super) fn forecast(
    known: &[Option<Chord>],
    scale: Option<Scale>,
    origin: usize,
    at: usize,
    len: usize,
    variant: usize,
) -> Option<Vec<Option<Chord>>> {
    let mut out: Vec<_> = (0..at).map(|b| known.get(b).copied().flatten()).collect();
    let phase = at.saturating_sub(origin) % 4;
    let seventh = out
        .iter()
        .rev()
        .take(8)
        .flatten()
        .any(|c| c.seventh.is_some());
    let table = scale.map(|s| if s.minor { &MINOR[..] } else { &MAJOR[..] });
    let recent: Option<Vec<usize>> = scale.and_then(|s| {
        out[at - phase.min(at)..]
            .iter()
            .map(|c| s.degree((*c)?.root))
            .collect()
    });
    let mut matching = table
        .into_iter()
        .flatten()
        .filter(|row| recent.as_ref().is_some_and(|r| row.starts_with(r)));
    // A complete four-bar phrase loops first. Its alternatives start elsewhere.
    let whole = phase == 0 && at >= origin + 4;
    let row = if whole && variant > 0 {
        let last: Vec<_> = out[at - 4..]
            .iter()
            .filter_map(|c| scale?.degree((*c)?.root))
            .collect();
        matching.filter(|r| r[..] != last[..]).nth(variant - 1)
    } else {
        matching.nth(variant)
    };
    let neural_chord = |seq: &[Option<Chord>], b: usize, rank: usize| -> Option<Chord> {
        let s = scale?;
        let to_rel = |c: Option<Chord>| -> Option<(u8, bool)> {
            let c = c?;
            Some(((c.root + 12 - s.root) % 12, c.third == 3))
        };
        let n = seq.len();
        let prev3 = [
            if n >= 3 { to_rel(seq[n - 3]) } else { None },
            if n >= 2 { to_rel(seq[n - 2]) } else { None },
            if n >= 1 { to_rel(seq[n - 1]) } else { None },
        ];
        if prev3[2].is_none() {
            return None;
        }
        let bar_in_phrase = b.saturating_sub(origin);
        let ranked = super::model::predict_harmony(
            prev3,
            s.minor,
            bar_in_phrase % 8,
            bar_in_phrase % 4 == 3,
        );
        let (rel_pc, is_min, _) = *ranked.get(rank).or_else(|| ranked.first())?;
        let root = (s.root + rel_pc) % 12;
        let third = if is_min { 3 } else { 4 };
        let fifth =
            if is_min && s.degree((root + 6) % 12).is_some() && s.degree((root + 7) % 12).is_none()
            {
                6
            } else {
                7
            };
        Some(Chord {
            root,
            third,
            fifth,
            seventh: seventh.then_some(if is_min { 10 } else { 11 }),
        })
    };
    if variant > 0 && row.is_none() && scale.is_none() {
        return None;
    }
    let heard = out.iter().any(Option::is_some);
    let mut free = false;
    for b in at..at + len {
        if let Some(c) = known.get(b).copied().flatten() {
            out.push(Some(c));
            continue;
        }
        free = true;
        let from_table = || {
            let row = row?;
            // Start the progression on its own first bar after a complete phrase.
            let step = if whole {
                b - at
            } else {
                b.saturating_sub(origin)
            };
            Some(scale?.chord(row[step % 4], seventh))
        };
        let next = if variant > 0 {
            from_table().or_else(|| neural_chord(&out, b, variant.min(3)))
        } else if heard {
            recall(&out)
                .or_else(|| (b >= origin + 4).then(|| out[b - 4]).flatten())
                .or_else(|| neural_chord(&out, b, 0))
                .or_else(from_table)
                .or_else(|| out.iter().rev().flatten().next().copied())
        } else {
            from_table().or_else(|| neural_chord(&out, b, 0))
        };
        out.push(next);
    }
    (variant == 0 || free).then_some(out)
}

/// What followed the longest matching run of chords, in the same place of a
/// four-bar phrase when there is a choice.
fn recall(seq: &[Option<Chord>]) -> Option<Chord> {
    let n = seq.len();
    let same = |a: usize, b: usize| match (seq[a], seq[b]) {
        (Some(x), Some(y)) => x.same(&y),
        _ => false,
    };
    for m in (1..=4.min(n.saturating_sub(1))).rev() {
        let hit = |aligned: bool| {
            (m..n)
                .rev()
                .filter(|j| !aligned || (n - j).is_multiple_of(4))
                .find(|&j| seq[j].is_some() && (1..=m).all(|k| same(j - k, n - k)))
        };
        if let Some(j) = hit(true).or_else(|| if m > 1 { hit(false) } else { None }) {
            return seq[j];
        }
    }
    // An immediate vamp or a two-bar alternation is evidence too.
    (n >= 3 && same(n - 1, n - 3))
        .then(|| seq[n - 2])
        .flatten()
        .or_else(|| (n >= 2 && same(n - 1, n - 2)).then(|| seq[n - 1]).flatten())
}

/// Carry one note from chord to chord. Chord tones keep their role and other
/// notes keep their scale distance from the root.
pub(super) fn carry(pitch: u8, from: Chord, to: Chord, scale: Option<Scale>) -> u8 {
    let p = i32::from(pitch);
    if from.same(&to) {
        return pitch;
    }
    let role = from.tones().position(|t| t == pitch % 12);
    let out = if let Some(k) = role {
        let tone = to.tones().nth(k).unwrap_or_else(|| {
            let step = scale.and_then(|s| Some(s.chord(s.degree(to.root)?, true)));
            step.and_then(|c| c.tones().nth(3)).unwrap_or(to.root)
        });
        place(tone, p)
    } else {
        let shift = place(to.root, i32::from(from.root) + 60) - i32::from(from.root) - 60;
        match scale {
            Some(s) if s.degree(pitch % 12).is_some() => s.snap(p + shift),
            _ => p + shift,
        }
    };
    fold(out)
}

/// A held note a semitone above a chord tone fights the chord. Move it to the
/// closest chord tone the other voices leave free.
fn settle(chord: &mut [u8], to: Chord) {
    let tone = |p: i32| to.tones().any(|t| i32::from(t) == p.rem_euclid(12));
    for i in 0..chord.len() {
        let p = i32::from(chord[i]);
        if tone(p) || !tone(p - 1) {
            continue;
        }
        let free =
            |q: &i32| tone(*q) && !chord.iter().any(|&v| i32::from(v) % 12 == q.rem_euclid(12));
        let q = [p - 1, p + 1, p + 2, p - 2, p + 3, p - 3]
            .into_iter()
            .find(free);
        chord[i] = fold(q.unwrap_or(p - 1));
    }
}

/// Move a chord with the least total motion, so inversions follow the hand.
pub(super) fn lead(pitches: &[u8], from: Chord, to: Chord, scale: Option<Scale>) -> Vec<u8> {
    let mut plain: Vec<u8> = pitches.iter().map(|&p| carry(p, from, to, scale)).collect();
    if pitches.len() >= 3 {
        settle(&mut plain, to);
    }
    let close = pitches.len() >= 3
        && pitches.windows(2).all(|w| w[0] < w[1])
        && pitches[pitches.len() - 1] - pitches[0] <= 14;
    if !close || from.same(&to) {
        return plain;
    }
    let mut tones: Vec<u8> = plain.iter().map(|p| p % 12).collect();
    tones.sort_unstable();
    tones.dedup();
    if tones.len() != pitches.len() {
        return plain;
    }
    let low = i32::from(pitches[0]);
    let mut best = plain;
    let cost = |v: &[u8]| -> i32 {
        v.iter()
            .zip(pitches)
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .sum()
    };
    let mut least = cost(&best);
    for start in low - 6..=low + 6 {
        let Some(k) = tones
            .iter()
            .position(|&t| i32::from(t) == start.rem_euclid(12))
        else {
            continue;
        };
        let mut p = start;
        let mut voicing = vec![];
        for i in 0..tones.len() {
            if i > 0 {
                let next = i32::from(tones[(k + i) % tones.len()]);
                p += (next - p).rem_euclid(12);
            }
            voicing.push(fold(p));
        }
        let c = cost(&voicing);
        if c < least {
            least = c;
            best = voicing;
        }
    }
    best
}

/// Keep a pitch inside the MIDI range without changing its note name.
pub(super) fn fold(mut p: i32) -> u8 {
    while p < 0 {
        p += 12;
    }
    while p > 127 {
        p -= 12;
    }
    p as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_demo_progression_in_flats() {
        let p = Project::demo();
        let names: Vec<_> = chords(&p, 8, None)
            .into_iter()
            .map(|c| c.unwrap().name(Scale::parse(&p.key)))
            .collect();
        assert_eq!(names[0], "Fm7");
        assert_eq!(names[2], "Dbmaj7");
        assert_eq!(names[6], "Cm7");
    }

    #[test]
    fn held_chords_avoid_a_semitone_above_a_chord_tone() {
        let s = Scale::parse("F minor");
        let (from, to) = (s.unwrap().chord(5, true), s.unwrap().chord(4, true));
        // The ninth of Dbmaj7 would become a flat ninth over Cm7.
        let next = lead(&[53, 60, 63], from, to, s);
        assert!(next.iter().all(|p| p % 12 != 1), "{next:?}");
        assert_eq!(next.len(), 3);
        assert!(next.windows(2).all(|w| w[0] < w[1]), "{next:?}");
    }

    #[test]
    fn forecasts_history_then_a_common_progression() {
        let s = Scale::parse("F minor");
        let chord = |d| s.unwrap().chord(d, false);
        let start = [Some(chord(0)), Some(chord(5))];
        let next = forecast(&start, s, 0, 2, 2, 0).unwrap();
        assert_eq!(next[2..], [Some(chord(2)), Some(chord(6))]);
        // The same start with a different answer already in the song.
        let song: Vec<_> = [0, 5, 3, 4, 0, 5].map(|d| Some(chord(d))).into();
        let next = forecast(&song, s, 0, 6, 2, 0).unwrap();
        assert_eq!(next[6..], [Some(chord(3)), Some(chord(4))]);
        let other = forecast(&start, s, 0, 2, 2, 1).unwrap();
        assert_eq!(other[2..], [Some(chord(6)), Some(chord(4))]);
        // Harmony that is already written is never replaced.
        let known = [Some(chord(0)), Some(chord(5)), Some(chord(1)), None];
        assert_eq!(forecast(&known, s, 0, 2, 2, 0).unwrap()[2], Some(chord(1)));
    }

    #[test]
    fn voice_leading_moves_less_than_parallel_motion() {
        let s = Scale::parse("C major");
        let c = |d| s.unwrap().chord(d, false);
        let v = lead(&[60, 64, 67], c(0), c(3), s);
        assert_eq!(v, [60, 65, 69]);
        assert_eq!(carry(62, c(0), c(4), s), 57);
    }
}
