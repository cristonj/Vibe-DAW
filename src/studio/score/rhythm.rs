//! What a part plays, written so that every beat stays in sight. The page and
//! MusicXML share it. The project stays untouched.
use super::*;

/// Ticks per quarter note. Thirds and thirty-seconds are both exact.
pub(super) const DIV: i32 = 24;

/// A sounding note, in ticks from the start of a bar. Notes held over from the
/// bar before start below zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub start: i32,
    pub end: i32,
    pub midi: u8,
    /// The same in every slice and bar the note crosses.
    pub id: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Slice {
    pub at: i32,
    pub duration: i32,
    pub notes: Vec<Span>,
}
/// Ticks in the beat a bar is counted in: a dotted quarter in compound time.
pub(super) fn pulse(sig: Signature) -> i32 {
    let compound = sig.denominator == 8 && sig.numerator >= 6 && sig.numerator.is_multiple_of(3);
    if compound { 36 } else { DIV }
}
pub(super) fn ticks(sig: Signature) -> i32 {
    (sig.length() * DIV as f32).round() as i32
}
/// Three in the time of two. No other written length is a multiple of these.
pub(super) fn third(ticks: i32) -> bool {
    matches!(ticks, 2 | 4 | 8 | 16)
}
/// The name of a written length, and whether it has a dot.
pub(super) fn value(ticks: i32) -> (&'static str, bool) {
    (
        match ticks {
            96.. => "whole",
            48.. => "half",
            24.. | 16 => "quarter",
            12.. | 8 => "eighth",
            6.. | 4 => "16th",
            _ => "32nd",
        },
        matches!(ticks, 9 | 18 | 36 | 72 | 144),
    )
}

/// The strength of each position in a bar.
struct Count {
    len: i32,
    steps: [i32; 6],
}
impl Count {
    fn new(sig: Signature) -> Self {
        let len = ticks(sig);
        let steps = if pulse(sig) == 36 {
            [3, 6, 12, 36, 72, 144]
        } else if len % 96 == 0 {
            [3, 6, 12, 24, 48, 96]
        } else if len % 144 == 0 {
            [3, 6, 12, 24, 72, 144]
        } else {
            // Three, five or seven beats have no middle.
            [3, 6, 12, 24, 1 << 20, 1 << 20]
        };
        Self { len, steps }
    }
    fn weight(&self, tick: i32) -> usize {
        self.steps.iter().rposition(|s| tick % s == 0).unwrap_or(0)
    }
    /// The strongest position inside a stretch, and how strong it is.
    fn inside(&self, a: i32, b: i32) -> Option<(usize, i32)> {
        (a / 3 + 1..=(b - 1) / 3)
            .map(|i| (self.weight(i * 3), i * 3))
            .max_by_key(|&(w, t)| (w, -t))
    }
    /// Whether one symbol can fill a stretch without hiding a beat.
    fn fits(&self, a: i32, d: i32, rest: bool) -> bool {
        let inner = self.inside(a, a + d).map_or(0, |m| m.0);
        let compound = self.steps[3] == 36;
        if compound {
            let r = a % 36;
            return match d {
                36 | 72 | 144 => a % d == 0,
                _ if inner >= 3 => false,
                24 => r == 0 || r == 12 && !rest,
                18 => r % 18 == 0 && !rest,
                3 | 6 | 12 => r % d == 0,
                9 => r % 12 == 0,
                _ => false,
            };
        }
        match d {
            3 | 6 | 12 | 24 | 48 | 96 => {
                let own = [3, 6, 12, 24, 48, 96].iter().position(|v| *v == d).unwrap();
                if rest {
                    return a % d == 0 && (d < 48 || inner <= 4 && self.steps[4] == 48);
                }
                a % d == 0 || a % (d / 2) == 0 && inner <= own
            }
            9 | 18 | 36 | 72 => {
                let half = d * 2 / 3;
                let own = [6, 12, 24, 48].iter().position(|v| *v == half).unwrap() + 1;
                if rest {
                    return d <= 18 && a % (half * 2) == 0;
                }
                (a % half == 0 || (a + d) % half == 0) && a % (d / 3) == 0 && inner <= own
            }
            _ => false,
        }
    }
    /// Splits a stretch at its strongest beats until every piece can be written.
    fn write(&self, a: i32, b: i32, rest: bool, thirds: &[bool], out: &mut Vec<(i32, i32)>) {
        let d = b - a;
        if d <= 0 {
            return;
        }
        if thirds.get((a / DIV) as usize) == Some(&true) && b <= (a / DIV + 1) * DIV {
            let r = a % DIV;
            let fits = match d {
                16 | 8 => r % 8 == 0,
                4 => r % 4 == 0,
                2 => true,
                _ => false,
            };
            if fits {
                out.push((a, d));
                return;
            }
            let cut = [8, 4, 2]
                .iter()
                .map(|s| (a / s + 1) * s)
                .find(|t| *t < b)
                .unwrap_or(b);
            // Uneven leftovers cannot happen on the grid, but must still end.
            if cut == b {
                out.push((a, d));
                return;
            }
            self.write(a, cut, rest, thirds, out);
            return self.write(cut, b, rest, thirds, out);
        }
        if self.fits(a, d, rest) {
            out.push((a, d));
        } else if let Some((_, cut)) = self.inside(a, b) {
            // With no middle to show, fewer and longer notes read best.
            let long = [96, 72, 48].map(|d| a + d).into_iter();
            let cut = long
                .filter(|_| !rest && self.steps[4] > self.len && a % DIV == 0)
                .find(|t| *t < b && self.fits(a, *t - a, rest))
                .unwrap_or(cut);
            self.write(a, cut, rest, thirds, out);
            self.write(cut, b, rest, thirds, out);
        } else {
            out.push((a, d));
        }
    }
}

/// The step each beat is played in, from where its notes start. Simple steps win
/// unless finer ones explain the timing clearly better. `thirds` is what it takes
/// to write a triplet, or None for never.
fn steps(onsets: &[f32], beats: usize, finest: i32, thirds: Option<f32>) -> Vec<i32> {
    // Players land within a few hundredths of a beat.
    const LOOSE: f32 = 1.3;
    let mut from = 0;
    (0..beats)
        .map(|i| {
            let start = (i as i32 * DIV) as f32;
            let to = from + onsets[from..].partition_point(|x| *x < start + DIV as f32);
            let here = &onsets[from..to];
            from = to;
            let cost = |&(step, price): &(i32, f32)| {
                let far = |x: &f32| {
                    let r = (x - start) / step as f32;
                    ((r - r.round()) * step as f32 / LOOSE).powi(2)
                };
                price + here.iter().map(far).sum::<f32>()
            };
            let third = thirds.unwrap_or(0.);
            let all = [
                (24, 0.),
                (12, 0.4),
                (6, 1.),
                (3, 2.2),
                (8, third),
                (4, third * 2.),
            ];
            let best = all
                .iter()
                .filter(|(step, _)| step % 3 == 0 || thirds.is_some() && finest <= step * 3 / 2)
                .min_by(|a, b| cost(a).total_cmp(&cost(b)))
                .unwrap()
                .0;
            if best % 3 == 0 {
                best.max(finest)
            } else {
                best
            }
        })
        .collect()
}

/// Rolled chords start together on the page, where their first note is.
fn gather(played: &mut [(f32, f32, u8)]) {
    const ROLL: f32 = 2. / DIV as f32;
    let mut from = 0;
    for i in 0..played.len() {
        let (a, _, midi) = played[i];
        // Separate attacks must overlap to form a rolled chord.
        if a - played[from].0 >= ROLL || played[from..i].iter().any(|n| n.2 == midi || n.1 <= a) {
            from = i;
        }
        played[i].0 = played[from].0;
    }
}

/// The bars of a part. Hits have no length of their own: each reaches the next
/// one but never past its beat, and is never tied.
pub(super) fn measures(
    p: &Project,
    t: &Track,
    hits: bool,
    first: u32,
    last: u32,
    o: &Score,
) -> Vec<Vec<Slice>> {
    let count = (last - first + 1) as usize;
    let starts: Vec<f32> = (first..=last).map(|n| p.meter.bar_start(n)).collect();
    let end = p.meter.bar_end(last);
    let sigs: Vec<Signature> = starts.iter().map(|a| p.meter.signature_at(*a)).collect();
    let mut base = vec![0];
    for sig in &sigs {
        base.push(base[base.len() - 1] + ticks(*sig));
    }
    let mut played = vec![];
    for c in &t.clips {
        if c.start >= end || c.end() <= starts[0] || c.muted && !o.muted {
            continue;
        }
        for n in &c.notes {
            let a = c.start + n.start;
            let b = (a + n.duration).min(c.end());
            if a < end && b > starts[0] && b > a {
                played.push((a, b, n.pitch));
            }
        }
    }
    played.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    gather(&mut played);
    let bar_of = |beat: f32| starts.partition_point(|s| *s <= beat).max(1) - 1;
    let within = |bar: usize, beat: f32| (beat - starts[bar]) * DIV as f32;
    let mut onsets = vec![vec![]; count];
    for n in &played {
        if n.0 >= starts[0] {
            let bar = bar_of(n.0);
            let x = within(bar, n.0);
            // A chord is one event, however many notes it has.
            if onsets[bar].last().is_none_or(|l: &f32| x > *l) {
                onsets[bar].push(x);
            }
        }
    }
    let read = |third: f32| -> Vec<Vec<i32>> {
        (0..count)
            .map(|i| {
                let beats = (ticks(sigs[i]) as usize).div_ceil(DIV as usize);
                let whole = ticks(sigs[i]) % DIV == 0;
                let thirds = o.thirds && pulse(sigs[i]) == DIV && whole;
                steps(&onsets[i], beats, o.grid, thirds.then_some(third))
            })
            .collect()
    };
    // Triplets keep company. One late note among straight ones is only late.
    let mut grids = read(1.6);
    let split = grids.iter().flatten().filter(|g| **g != DIV).count();
    let thirds = grids.iter().flatten().filter(|g| **g % 3 != 0).count();
    if thirds > 0 && thirds < split {
        grids = read(1.6 + 2.5 * (1. - thirds as f32 / split as f32));
    }
    // Round every note once, so bars agree about notes that cross between them.
    let round = |beat: f32, start: bool| {
        let bar = bar_of(beat);
        let x = within(bar, beat);
        let i = ((x - if start { 0. } else { 0.01 }) / DIV as f32).max(0.) as usize;
        let mut step = grids[bar].get(i).copied().unwrap_or(o.grid);
        if !start && step % 3 == 0 {
            step = o.grid;
        }
        let origin = i as i32 * DIV;
        let tick = origin + ((x - origin as f32) / step as f32).round() as i32 * step;
        (base[bar] + tick.min(ticks(sigs[bar])), step)
    };
    let mut bars: Vec<Vec<Span>> = vec![vec![]; count];
    let total = base[count];
    for (id, &(a, b, midi)) in played.iter().enumerate() {
        let (start, step) = if a < starts[0] {
            (-1, o.grid)
        } else {
            round(a, true)
        };
        let end = if b > end + 1e-3 {
            total + 1
        } else {
            round(b, false).0
        };
        let end = end.max(start + step);
        if start >= total || end <= 0 {
            continue;
        }
        let mut bar = base.partition_point(|x| *x <= start).max(1) - 1;
        while bar < count && base[bar] < end {
            bars[bar].push(Span {
                start: start - base[bar],
                end: end - base[bar],
                midi,
                id,
            });
            bar += 1;
        }
    }
    bars.into_iter()
        .enumerate()
        .map(|(i, notes)| {
            let thirds: Vec<_> = grids[i].iter().map(|g| g % 3 != 0).collect();
            slices(notes, sigs[i], hits, &thirds)
        })
        .collect()
}

fn slices(mut notes: Vec<Span>, sig: Signature, hits: bool, thirds: &[bool]) -> Vec<Slice> {
    let count = Count::new(sig);
    let len = count.len;
    notes.sort_by_key(|s| (s.start, s.midi));
    if hits {
        notes.retain(|n| n.start >= 0);
        let beat = pulse(sig);
        let starts: Vec<_> = notes.iter().map(|n| n.start).collect();
        for n in &mut notes {
            let next = starts[starts.partition_point(|s| *s <= n.start)..].first();
            let end = (n.start / beat + 1) * beat;
            n.end = next.map_or(end, |s| end.min(*s)).min(len);
        }
    }
    if notes.is_empty() {
        return vec![Slice {
            at: 0,
            duration: len,
            notes: vec![],
        }];
    }
    let mut edges = vec![0, len];
    edges.extend(
        notes
            .iter()
            .flat_map(|n| [n.start.clamp(0, len), n.end.clamp(0, len)]),
    );
    for i in (0..thirds.len()).filter(|i| thirds[*i]) {
        edges.extend([i as i32 * DIV, ((i as i32 + 1) * DIV).min(len)]);
    }
    edges.sort_unstable();
    edges.dedup();
    let mut out = vec![];
    let mut pieces = vec![];
    let mut active = std::collections::BTreeMap::<u8, Span>::new();
    let mut it = notes.into_iter().peekable();
    for pair in edges.windows(2) {
        let at = pair[0];
        active.retain(|_, n| n.end > at);
        while let Some(n) = it.next_if(|n| n.start <= at) {
            // The same key again takes over from the one still sounding.
            let end = active.get(&n.midi).map_or(n.end, |old| old.end.max(n.end));
            active.insert(n.midi, Span { end, ..n });
        }
        pieces.clear();
        count.write(at, pair[1], active.is_empty(), thirds, &mut pieces);
        for &(at, duration) in &pieces {
            out.push(Slice {
                at,
                duration,
                notes: active.values().copied().collect(),
            });
            if hits {
                active.clear();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(sig: Signature, notes: &[(f32, f32)]) -> String {
        let mut p = Project::demo();
        p.meter = Default::default();
        if sig != Signature::new(4, 4) {
            p.meter = serde_json::from_value(serde_json::json!([
                {"bar":1,"start":0.,"numerator":sig.numerator,"denominator":sig.denominator}
            ]))
            .unwrap();
        }
        let mut c = Clip::new("Line", 0., 8.);
        for (i, &(a, d)) in notes.iter().enumerate() {
            let rolled = i > 0 && a - notes[i - 1].0 < 0.05;
            c.add(60 + 4 * i as u8 * u8::from(rolled), a, d, 0.8);
        }
        p.tracks[0].clips = vec![c].into();
        let o = Score::new(&p);
        let bars = measures(&p, &p.tracks[0], false, 1, 1, &o);
        let names: Vec<_> = bars[0]
            .iter()
            .map(|s| {
                let held = s.notes.iter().any(|n| n.end > s.at + s.duration);
                format!(
                    "{}{}{}",
                    if s.notes.is_empty() { "r" } else { "" },
                    s.duration,
                    if held { "~" } else { "" }
                )
            })
            .collect();
        assert_eq!(
            bars[0].iter().map(|s| s.duration).sum::<i32>(),
            ticks(sig),
            "{names:?}"
        );
        names.join(" ")
    }

    #[test]
    fn rhythms_keep_the_beat_in_sight() {
        let four = Signature::new(4, 4);
        for (notes, expected) in [
            // Syncopation inside half a bar stays whole. Across the middle it ties.
            (
                &[(0., 0.5), (0.5, 1.), (1.5, 0.5), (2., 2.)][..],
                "12 24 12 48",
            ),
            (&[(0., 1.5), (1.5, 2.5)], "36 12~ 48"),
            (&[(0., 1.), (1., 2.), (3., 1.)], "24 48 24"),
            (&[(3., 1.)], "r48 r24 24"),
            (&[(0.25, 0.75)], "r6 18 r24 r48"),
            (&[(0., 0.25), (0.75, 0.25)], "6 r12 6 r24 r48"),
            (&[], "r96"),
            // A shuffle, in the thirds it is played in.
            (
                &[(0., 0.667), (0.667, 0.333), (1., 0.667), (1.667, 0.333)],
                "16 8 16 8 r48",
            ),
            (
                &[(0., 0.3333), (0.3333, 0.3333), (0.6667, 0.3333), (1., 3.)],
                "8 8 8 72",
            ),
        ] {
            let got = written(four, notes);
            // Rests fall on beats, so a silent beat may sit beside the next.
            assert_eq!(got.replace("r6 r6", "r12"), expected, "{notes:?}");
        }
        assert_eq!(
            written(Signature::new(3, 4), &[(0., 3.)]),
            "72",
            "a dotted half fills three beats"
        );
        for (sig, expected) in [
            ((5, 4), "96~ 24"),
            ((7, 8), "72~ 12"),
            ((13, 8), "96~ 48~ 12"),
        ] {
            let sig = Signature::new(sig.0, sig.1);
            assert_eq!(written(sig, &[(0., sig.length())]), expected);
        }
        assert_eq!(
            written(Signature::new(6, 8), &[(0., 1.), (1., 0.5), (1.5, 1.5)]),
            "24 12 36"
        );
    }

    #[test]
    fn loose_playing_lands_on_the_same_beats() {
        let mut run = [(0., 0.03, 60), (0.05, 0.4, 62), (0.07, 0.4, 65)];
        gather(&mut run);
        assert_eq!(run.map(|n| n.0), [0., 0.05, 0.05]);
        // A rolled chord is one chord, and one late note is no triplet.
        let rolled = [(0.767, 0.2), (0.79, 0.18), (0.82, 0.15)];
        assert_eq!(written(Signature::new(4, 4), &rolled), "r18 6 r24 r48");
        let straight = [
            (0., 0.5),
            (0.5, 0.5),
            (1., 0.6),
            (1.68, 0.3),
            (2.25, 0.5),
            (3.5, 0.5),
        ];
        let got = written(Signature::new(4, 4), &straight);
        let thirds = got
            .split([' ', '~'])
            .any(|v| matches!(v.trim_start_matches('r'), "8" | "16"));
        assert!(!thirds, "{got}");
        // Up to 15 ms late or early at 120 BPM.
        let loose = [
            (0.02, 0.45),
            (0.53, 0.45),
            (0.98, 0.47),
            (1.52, 0.5),
            (2.03, 1.9),
        ];
        assert_eq!(written(Signature::new(4, 4), &loose), "12 12 12 12 48");
    }
}
