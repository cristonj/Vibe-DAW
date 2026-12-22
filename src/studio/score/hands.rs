//! Where a player's hands go: frets for tab, fingers for keys and bows, valves
//! and slides for brass. Each part is planned as a whole, so a hand stays put
//! whenever it can.

/// Open strings from the highest, in the order tab is written.
#[derive(Debug, PartialEq)]
pub(super) struct Tuning {
    pub name: &'static str,
    pub open: &'static [u8],
}
const fn tuning(name: &'static str, open: &'static [u8]) -> Tuning {
    Tuning { name, open }
}
const GUITAR: &[Tuning] = &[
    tuning("Standard", &[64, 59, 55, 50, 45, 40]),
    tuning("Drop D", &[64, 59, 55, 50, 45, 38]),
    tuning("Half step down", &[63, 58, 54, 49, 44, 39]),
    tuning("D standard", &[62, 57, 53, 48, 43, 38]),
    tuning("Drop C", &[62, 57, 53, 48, 43, 36]),
    tuning("Open G", &[62, 59, 55, 50, 43, 38]),
    tuning("Open D", &[62, 57, 54, 50, 45, 38]),
    tuning("DADGAD", &[62, 57, 55, 50, 45, 38]),
    tuning("7 strings", &[64, 59, 55, 50, 45, 40, 35]),
    tuning("8 strings", &[64, 59, 55, 50, 45, 40, 35, 30]),
];
const BASS: &[Tuning] = &[
    tuning("4 strings", &[43, 38, 33, 28]),
    tuning("Drop D", &[43, 38, 33, 26]),
    tuning("5 strings", &[43, 38, 33, 28, 23]),
    tuning("6 strings", &[48, 43, 38, 33, 28, 23]),
];
pub(super) fn tunings(instrument: &str) -> &'static [Tuning] {
    match instrument {
        "Guitar" => GUITAR,
        "Bass guitar" => BASS,
        _ => &[],
    }
}
/// How to read what is written for an instrument. None if nothing is.
pub(super) fn guide(instrument: &str) -> Option<&'static str> {
    Some(match instrument {
        "Guitar" | "Bass guitar" => {
            "Tab lines are strings, lowest at the bottom. Numbers are frets, 0 is open."
        }
        "Piano" | "Piano left" | "Piano right" => "1 is the thumb, 5 the little finger.",
        "Violin" | "Viola" | "Cello" | "Double bass" => {
            "1 is the index finger, 0 is open. I is the highest string."
        }
        "Trumpet in Bb" | "Tuba" => "Numbers are the valves to press, 0 is open.",
        "Trombone" => "Numbers are slide positions, 1 is closest.",
        _ => return None,
    })
}
/// The simplest tuning that reaches the lowest note.
pub(super) fn reaching(all: &'static [Tuning], lowest: u8) -> &'static Tuning {
    all.iter()
        .find(|t| t.open.iter().any(|o| *o <= lowest))
        .unwrap_or(&all[all.len() - 1])
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Place {
    /// Counted from the highest. Zero when there is no string.
    pub string: u8,
    pub fret: u8,
    /// Zero is an open string.
    pub finger: u8,
}
#[derive(Clone, Copy)]
pub(super) struct Struck {
    pub id: usize,
    pub midi: u8,
    /// When it stops ringing, in seconds.
    pub until: f32,
}
/// Notes that start together, lowest first.
pub(super) struct Chord {
    pub time: f32,
    pub notes: Vec<Struck>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Player {
    Frets(&'static [u8], f32),
    /// The left hand mirrors the right.
    Keys {
        left: bool,
    },
    Bow(Bow),
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Bow {
    Violin,
    Viola,
    Cello,
    Bass,
}
impl Player {
    pub fn of(instrument: &str, open: Option<&'static [u8]>, left: bool) -> Option<Self> {
        Some(match (instrument, open) {
            ("Guitar", Some(open)) => Self::Frets(open, 648.),
            ("Bass guitar", Some(open)) => Self::Frets(open, 864.),
            ("Piano" | "Piano right", _) => Self::Keys { left },
            ("Piano left", _) => Self::Keys { left: true },
            ("Violin", _) => Self::Bow(Bow::Violin),
            ("Viola", _) => Self::Bow(Bow::Viola),
            ("Cello", _) => Self::Bow(Bow::Cello),
            ("Double bass", _) => Self::Bow(Bow::Bass),
            _ => return None,
        })
    }
}

/// One way to play a chord.
#[derive(Clone)]
struct Grip {
    /// One per note. None is left out.
    places: Vec<Option<Place>>,
    /// Where the hand is. Zero when open strings leave it free.
    hand: u8,
    cost: f32,
}
const MANY: usize = 32;
const BEAM: usize = 20;

fn along(scale: f32, fret: u8) -> f32 {
    scale * (1. - (-f32::from(fret) / 12.).exp2())
}
/// How far a hand must open between two frets.
fn stretch(scale: f32, from: u8, to: u8) -> f32 {
    let mm = along(scale, to) - along(scale, from);
    if mm > 136. {
        f32::INFINITY
    } else {
        ((mm - 98.).max(0.) / 14.).powi(2)
    }
}

fn frets(notes: &[u8], open: &[u8], scale: f32) -> Vec<Grip> {
    // More notes than strings: keep the outer ones and drop doubled octaves first.
    let mut keep: Vec<usize> = (0..notes.len()).collect();
    while keep.len() > open.len() {
        let doubled = |k: &usize| {
            keep.iter()
                .any(|j| j != k && (notes[*j] as i32 - notes[*k] as i32) % 12 == 0)
        };
        let inner = &keep[1..keep.len() - 1];
        let drop = inner.iter().position(doubled).unwrap_or(inner.len() / 2) + 1;
        keep.remove(drop);
    }
    keep.reverse();
    let mut found: Vec<(Vec<Option<Place>>, f32)> = vec![];
    fn choose(
        rest: &[usize],
        notes: &[u8],
        open: &[u8],
        scale: f32,
        at: (u16, u8, u8, f32),
        now: &mut Vec<Option<Place>>,
        out: &mut Vec<(Vec<Option<Place>>, f32)>,
    ) {
        let (used, lo, hi, cost) = at;
        let Some((&i, rest)) = rest.split_first() else {
            out.push((now.clone(), cost));
            return;
        };
        let mut placed = false;
        for (s, o) in open.iter().enumerate() {
            let Some(fret) = notes[i].checked_sub(*o).filter(|f| *f <= 24) else {
                continue;
            };
            if used & 1 << s != 0 {
                continue;
            }
            let (lo, hi) = if fret == 0 {
                (lo, hi)
            } else {
                (lo.min(fret), hi.max(fret))
            };
            if hi > 0 && !stretch(scale, lo, hi).is_finite() {
                continue;
            }
            placed = true;
            now[i] = Some(Place {
                string: s as u8 + 1,
                fret,
                finger: 0,
            });
            let at = (used | 1 << s, lo, hi, cost);
            choose(rest, notes, open, scale, at, now, out);
            now[i] = None;
        }
        // Leaving a note out is the last resort.
        if !placed || notes.len() > 3 {
            choose(
                rest,
                notes,
                open,
                scale,
                (used, lo, hi, cost + 5.),
                now,
                out,
            );
        }
    }
    let mut now = vec![None; notes.len()];
    choose(
        &keep,
        notes,
        open,
        scale,
        (0, u8::MAX, 0, 0.),
        &mut now,
        &mut found,
    );
    let mut grips = vec![];
    for (places, dropped) in found {
        let mut held: Vec<Place> = places.iter().flatten().copied().collect();
        held.sort_by_key(|p| p.string);
        let pressed: Vec<_> = held.iter().filter(|p| p.fret > 0).collect();
        let mut cost = dropped;
        // One finger can lie across neighbouring strings on the same fret.
        let low = pressed.iter().map(|p| p.fret).min().unwrap_or(0);
        let mut fingers = 0;
        for (i, p) in pressed.iter().enumerate() {
            let barred = pressed[..i].iter().rev().any(|q| {
                q.fret == p.fret
                    && held
                        .iter()
                        .filter(|m| {
                            (q.string..p.string).contains(&m.string) && m.string != q.string
                        })
                        .all(|m| {
                            if p.fret == low {
                                m.fret >= low
                            } else {
                                m.fret == p.fret
                            }
                        })
            });
            fingers += i32::from(!barred);
        }
        if fingers > 4 {
            cost += 8.;
        }
        if held.len() > 2 {
            let across = held[held.len() - 1].string - held[0].string + 1;
            cost += 0.3 * (f32::from(across) - held.len() as f32);
        }
        let opened = held.len() - pressed.len();
        if pressed.is_empty() {
            grips.push(Grip {
                places,
                hand: 0,
                cost,
            });
            continue;
        }
        let high = pressed.iter().map(|p| p.fret).max().unwrap_or(0);
        let reach = if pressed.len() == 1 { 3 } else { 1 };
        for hand in low.saturating_sub(reach).max(1)..=low {
            let s = stretch(scale, hand, high);
            if s.is_finite() {
                let far = if hand > 4 { 0.35 * opened as f32 } else { 0. };
                grips.push(Grip {
                    places: places.clone(),
                    hand,
                    cost: cost + s + 0.05 * f32::from(hand) + far,
                });
            }
        }
    }
    grips
}

/// The intervals each pair of fingers can play, from Parncutt's piano model:
/// practical, comfortable and relaxed lower limits, then the upper ones.
const SPANS: [[i32; 6]; 10] = [
    [-5, -3, 1, 5, 8, 10],
    [-4, -2, 3, 7, 10, 12],
    [-3, -1, 5, 9, 12, 14],
    [-1, 1, 7, 10, 13, 15],
    [1, 1, 1, 2, 3, 5],
    [1, 1, 3, 4, 5, 7],
    [2, 2, 5, 6, 8, 10],
    [1, 1, 1, 2, 2, 4],
    [1, 1, 3, 4, 5, 7],
    [1, 1, 1, 2, 3, 5],
];
fn reach(a: u8, b: u8, interval: i32) -> f32 {
    if a == b {
        return if interval == 0 {
            0.
        } else {
            2.5 + 0.2 * interval.abs() as f32
        };
    }
    let (a, b, interval) = if a < b {
        (a, b, interval)
    } else {
        (b, a, -interval)
    };
    let row = [0, 4, 7, 9][a as usize - 1] + (b - a) as usize - 1;
    let [p, c, r, s, d, q] = SPANS[row];
    let over = |x: i32| x.max(0) as f32;
    let thumb = if a == 1 { 1. } else { 2. };
    over(r - interval) * thumb
        + over(interval - s)
        + 2. * (over(c - interval) + over(interval - d))
        + 10. * (over(p - interval) + over(interval - q))
}
fn keys(notes: &[u8], left: bool) -> Vec<Grip> {
    // Mirror the left hand, so the thumb always plays the first note.
    let at = |i: usize| {
        if left {
            -i32::from(notes[notes.len() - 1 - i])
        } else {
            i32::from(notes[i])
        }
    };
    let n = notes.len().min(5);
    let mut grips = vec![];
    for mask in 0_u8..32 {
        if mask.count_ones() as usize != n {
            continue;
        }
        let fingers: Vec<u8> = (1..=5).filter(|f| mask & 1 << (f - 1) != 0).collect();
        let mut cost = 0.;
        for i in 0..n {
            for j in i + 1..n {
                cost += reach(fingers[i], fingers[j], at(j) - at(i)) / (n - 1) as f32;
            }
            let black = matches!(at(i).abs() % 12, 1 | 3 | 6 | 8 | 10);
            cost += match fingers[i] {
                1 if black => 1.,
                5 if black => 0.6,
                // Full chords rest on the outer fingers.
                5 if n > 2 => 0.,
                4 | 5 => 0.3,
                _ => 0.,
            };
        }
        let mut places = vec![None; notes.len()];
        for (i, finger) in fingers.iter().enumerate() {
            let k = if left { notes.len() - 1 - i } else { i };
            places[k] = Some(Place {
                finger: *finger,
                ..Place::default()
            });
        }
        grips.push(Grip {
            places,
            hand: 0,
            cost,
        });
    }
    grips
}

impl Bow {
    fn open(self) -> &'static [u8] {
        match self {
            Bow::Violin => &[76, 69, 62, 55],
            Bow::Viola => &[69, 62, 55, 48],
            Bow::Cello => &[57, 50, 43, 36],
            Bow::Bass => &[43, 38, 33, 28],
        }
    }
    /// Finger, semitones above the first finger's usual place, and effort.
    fn frame(self) -> &'static [(u8, i32, f32)] {
        match self {
            Bow::Violin | Bow::Viola => &[
                (1, 0, 0.),
                (1, -1, 0.3),
                (2, 1, 0.),
                (2, 2, 0.),
                (3, 3, 0.),
                (3, 4, 0.2),
                (4, 5, 0.1),
                (4, 4, 0.3),
            ],
            Bow::Cello => &[
                (1, 0, 0.),
                (1, -1, 0.5),
                (2, 1, 0.),
                (3, 2, 0.),
                (4, 3, 0.),
                (4, 4, 0.7),
            ],
            Bow::Bass => &[(1, 0, 0.), (2, 1, 0.), (4, 2, 0.)],
        }
    }
}
fn bow(notes: &[u8], kind: Bow) -> Vec<Grip> {
    let mut grips = vec![];
    let single = |midi: u8, hand: i32| {
        let mut all = vec![];
        for (s, open) in kind.open().iter().enumerate() {
            let above = i32::from(midi) - i32::from(*open);
            let string = s as u8 + 1;
            if above == 0 {
                let place = Place {
                    string,
                    fret: 0,
                    finger: 0,
                };
                all.push((place, if hand <= 2 { 0.1 } else { 0.6 }));
            }
            for &(finger, offset, cost) in kind.frame() {
                if above > 0 && hand + offset == above {
                    let place = Place {
                        string,
                        fret: above as u8,
                        finger,
                    };
                    all.push((place, cost));
                }
            }
        }
        all
    };
    for hand in 1..=19_i32 {
        let high = 0.18 * f32::from((hand - 2).unsigned_abs() as u8);
        let options: Vec<_> = notes.iter().map(|n| single(*n, hand)).collect();
        match options.as_slice() {
            [one] => grips.extend(one.iter().map(|&(p, c)| Grip {
                places: vec![Some(p)],
                hand: if p.fret == 0 { 0 } else { hand as u8 },
                cost: c + if p.fret == 0 { 0. } else { high },
            })),
            // Two strings can sound together. In a wider chord mark the top.
            [.., low, top] => {
                for &(a, x) in low {
                    for &(b, y) in top {
                        if a.string == b.string + 1 && (a.finger != b.finger || a.fret == b.fret) {
                            let mut places = vec![None; notes.len()];
                            places[notes.len() - 2] = Some(a);
                            places[notes.len() - 1] = Some(b);
                            grips.push(Grip {
                                places,
                                hand: hand as u8,
                                cost: x + y + high,
                            });
                        }
                    }
                }
            }
            [] => {}
        }
    }
    if grips.is_empty() && notes.len() > 1 {
        for mut g in bow(&notes[notes.len() - 1..], kind) {
            let top = g.places.pop().flatten();
            g.places = vec![None; notes.len()];
            g.places[notes.len() - 1] = top;
            g.cost += 4.;
            grips.push(g);
        }
    }
    grips
}

#[derive(Clone)]
struct State {
    cost: f32,
    hand: u8,
    /// String or finger, fret, and when it is free again.
    busy: Vec<(u8, u8, f32)>,
    from: usize,
    grip: usize,
}

/// Plans a whole part. The result is indexed by note id.
pub(super) fn plan(player: Player, chords: &[Chord], count: usize) -> Vec<Option<Place>> {
    let grips = |notes: &[Struck]| {
        let midi: Vec<u8> = notes.iter().map(|n| n.midi).collect();
        let mut all = match player {
            Player::Frets(open, scale) => frets(&midi, open, scale),
            Player::Keys { left } => keys(&midi, left),
            Player::Bow(kind) => bow(&midi, kind),
        };
        all.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        all.truncate(MANY);
        all
    };
    let is_keys = matches!(player, Player::Keys { .. });
    let shift = |a: u8, b: u8| match player {
        Player::Frets(_, scale) => 0.6 + (along(scale, a) - along(scale, b)).abs() / 45.,
        _ => 1. + 0.12 * f32::from(a.abs_diff(b)),
    };
    let mut known = std::collections::HashMap::<Vec<u8>, std::rc::Rc<Vec<Grip>>>::new();
    let mut beam = vec![State {
        cost: 0.,
        hand: 0,
        busy: vec![],
        from: 0,
        grip: 0,
    }];
    let mut steps: Vec<(Vec<State>, std::rc::Rc<Vec<Grip>>)> = vec![];
    let mut before: Option<&Chord> = None;
    for chord in chords {
        let key: Vec<u8> = chord.notes.iter().map(|n| n.midi).collect();
        let options = known
            .entry(key)
            .or_insert_with(|| std::rc::Rc::new(grips(&chord.notes)))
            .clone();
        let gap = before.map_or(9., |b| chord.time - b.time);
        // Moving is hard when there is no time for it.
        let hurry = (0.3 / gap.max(0.02)).clamp(0.4, 2.);
        let mut next = Vec::with_capacity(beam.len() * options.len().max(1));
        for (from, state) in beam.iter().enumerate() {
            if options.is_empty() {
                let mut kept = state.clone();
                (kept.from, kept.grip) = (from, usize::MAX);
                next.push(kept);
                continue;
            }
            for (grip, g) in options.iter().enumerate() {
                let mut cost = state.cost + g.cost;
                if state.hand > 0 && g.hand > 0 && state.hand != g.hand {
                    cost += shift(state.hand, g.hand) * hurry;
                }
                for p in g.places.iter().flatten() {
                    let own = if is_keys { p.finger } else { p.string };
                    if state
                        .busy
                        .iter()
                        .any(|b| b.0 == own && b.2 > chord.time + 0.04)
                    {
                        cost += if is_keys { 5. } else { 2.5 };
                    }
                }
                // Compare the outer notes with the chord just played.
                if let (Some(b), Some((_, last))) = (before, steps.last())
                    && gap < 1.5
                    && let Some(old) = last.get(state.grip)
                {
                    let ends = |c: &Chord, g: &Grip, top: bool| {
                        let mut it = c.notes.iter().zip(&g.places);
                        let hit = |(n, p): (&Struck, &Option<Place>)| Some((n.midi, (*p)?));
                        if top {
                            it.rev().find_map(hit)
                        } else {
                            it.find_map(hit)
                        }
                    };
                    let mut move_ = 0.;
                    for top in [false, true] {
                        let (Some((m, p)), Some((n, q))) = (ends(b, old, top), ends(chord, g, top))
                        else {
                            continue;
                        };
                        move_ += if let Player::Keys { left } = player {
                            let up = i32::from(n) - i32::from(m);
                            reach(p.finger, q.finger, if left { -up } else { up })
                        } else {
                            0.12 * f32::from(p.string.abs_diff(q.string))
                        } / 2.;
                    }
                    cost += move_ * if is_keys { hurry.min(1.) } else { 1. };
                }
                next.push(State {
                    cost,
                    hand: if g.hand > 0 { g.hand } else { state.hand },
                    busy: vec![],
                    from,
                    grip,
                });
            }
        }
        next.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        // Keep different ways to play this chord, not one way from many pasts.
        let mut seen = vec![0_u8; options.len().max(1)];
        next.retain(|s| {
            let n = &mut seen[s.grip.min(options.len().saturating_sub(1))];
            *n += 1;
            *n <= 2
        });
        next.truncate(BEAM);
        for s in &mut next {
            s.busy = beam[s.from]
                .busy
                .iter()
                .filter(|b| b.2 > chord.time + 0.04)
                .copied()
                .collect();
            if let Some(g) = options.get(s.grip) {
                for (n, p) in chord.notes.iter().zip(&g.places) {
                    let Some(p) = p else { continue };
                    let own = if is_keys { p.finger } else { p.string };
                    s.busy.retain(|b| b.0 != own);
                    s.busy.push((own, p.fret, n.until));
                }
            }
        }
        beam = next.clone();
        steps.push((next, options));
        before = Some(chord);
    }
    let mut out = vec![None; count];
    let mut at = 0;
    for ((states, options), chord) in steps.iter().zip(chords).rev() {
        let Some(s) = states.get(at) else { break };
        if let Some(g) = options.get(s.grip) {
            for (n, p) in chord.notes.iter().zip(&g.places) {
                out[n.id] = *p;
            }
        }
        at = s.from;
    }
    out
}

/// Valves or slide positions, for brass written at sounding pitch.
pub(super) fn brass(instrument: &str, midi: u8) -> Option<&'static str> {
    const VALVES: [&str; 7] = ["0", "2", "1", "1-2", "2-3", "1-3", "1-2-3"];
    const SLIDE: [&str; 7] = ["1", "2", "3", "4", "5", "6", "7"];
    // Open notes, without the seventh harmonics, which are flat.
    let (open, names): (&[u8], _) = match instrument {
        "Trumpet in Bb" => (&[58, 65, 70, 74, 77, 82, 84, 86], VALVES),
        "Tuba" => (&[34, 41, 46, 50, 53, 58, 60, 62], VALVES),
        "Trombone" => (&[46, 53, 58, 62, 65, 70, 72, 74], SLIDE),
        _ => return None,
    };
    let above = open.iter().find(|o| **o >= midi)? - midi;
    names.get(above as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(player: Player, chords: &[&[u8]], step: f32) -> Vec<Vec<Option<Place>>> {
        let mut id = 0;
        let chords: Vec<Chord> = chords
            .iter()
            .enumerate()
            .map(|(i, notes)| Chord {
                time: i as f32 * step,
                notes: notes
                    .iter()
                    .map(|midi| {
                        id += 1;
                        Struck {
                            id: id - 1,
                            midi: *midi,
                            until: (i + 1) as f32 * step,
                        }
                    })
                    .collect(),
            })
            .collect();
        let all = plan(player, &chords, id);
        let mut it = all.into_iter();
        chords
            .iter()
            .map(|c| it.by_ref().take(c.notes.len()).collect())
            .collect()
    }
    fn tab(open: &'static [u8], chords: &[&[u8]]) -> Vec<String> {
        line(Player::Frets(open, 648.), chords, 0.25)
            .iter()
            .map(|places| {
                let mut row = vec!["x".to_string(); open.len()];
                for p in places.iter().flatten() {
                    row[open.len() - p.string as usize] = p.fret.to_string();
                }
                row.join("")
            })
            .collect()
    }

    #[test]
    fn common_chords_get_their_common_shapes() {
        let open = GUITAR[0].open;
        assert_eq!(
            tab(
                open,
                &[
                    &[40, 47, 52, 55, 59, 64], // E minor
                    &[43, 47, 50, 55, 59, 67], // G
                    &[48, 52, 55, 60, 64],     // C
                    &[50, 57, 62, 66],         // D
                    &[45, 52, 57, 60, 64],     // A minor
                    &[41, 48, 53, 57, 60, 65], // F
                ]
            ),
            ["022000", "320003", "x32010", "xx0232", "x02210", "133211"]
        );
    }

    #[test]
    fn riffs_stay_in_one_place_and_every_fret_sounds_its_note() {
        let open = GUITAR[0].open;
        let scale = [57, 60, 62, 64, 67, 69, 72, 74, 76, 79, 81, 84_u8];
        let chords: Vec<&[u8]> = scale.iter().map(std::slice::from_ref).collect();
        let places = line(Player::Frets(open, 648.), &chords, 0.12);
        let mut frets = vec![];
        for (midi, p) in scale.iter().zip(&places) {
            let p = p[0].expect("every note is reachable");
            assert_eq!(open[p.string as usize - 1] + p.fret, *midi);
            frets.push(p.fret);
        }
        // The A minor box and its neighbours, without leaping along the neck.
        let jumps = frets.windows(2).filter(|w| w[0].abs_diff(w[1]) > 5).count();
        assert_eq!(jumps, 0, "{frets:?}");
    }

    #[test]
    fn low_notes_choose_a_tuning_that_reaches_them() {
        assert_eq!(reaching(GUITAR, 40).name, "Standard");
        assert_eq!(reaching(GUITAR, 38).name, "Drop D");
        assert_eq!(reaching(GUITAR, 36).name, "Drop C");
        assert_eq!(reaching(GUITAR, 35).name, "7 strings");
        assert_eq!(reaching(BASS, 23).name, "5 strings");
        assert_eq!(reaching(GUITAR, 12).name, "8 strings");
    }

    #[test]
    fn scales_use_the_fingers_teachers_write() {
        let fingers = |left, notes: &[u8]| -> Vec<u8> {
            let chords: Vec<&[u8]> = notes.iter().map(std::slice::from_ref).collect();
            line(Player::Keys { left }, &chords, 0.25)
                .iter()
                .map(|p| p[0].unwrap().finger)
                .collect()
        };
        let c = [60, 62, 64, 65, 67, 69, 71, 72];
        assert_eq!(fingers(false, &c), [1, 2, 3, 1, 2, 3, 4, 5]);
        let down: Vec<u8> = c.iter().rev().map(|n| n - 12).collect();
        assert_eq!(fingers(true, &down), [1, 2, 3, 1, 2, 3, 4, 5]);
        let triad = line(Player::Keys { left: false }, &[&[60, 64, 67]], 1.);
        assert_eq!(
            triad[0]
                .iter()
                .map(|p| p.unwrap().finger)
                .collect::<Vec<_>>(),
            [1, 3, 5]
        );
    }

    #[test]
    fn violins_start_in_first_position_and_brass_uses_real_valves() {
        let notes = [55, 57, 59, 60, 62, 64, 66, 67, 69_u8];
        let chords: Vec<&[u8]> = notes.iter().map(std::slice::from_ref).collect();
        let got: Vec<_> = line(Player::Bow(Bow::Violin), &chords, 0.3)
            .iter()
            .map(|p| p[0].unwrap())
            .map(|p| (p.string, p.finger))
            .collect();
        assert_eq!(got[..4], [(4, 0), (4, 1), (4, 2), (4, 3)]);
        assert_eq!(got[5..8], [(3, 1), (3, 2), (3, 3)]);
        assert_eq!(brass("Trumpet in Bb", 58), Some("0"));
        assert_eq!(brass("Trumpet in Bb", 60), Some("1-3"));
        assert_eq!(brass("Trumpet in Bb", 79), Some("1-2"));
        assert_eq!(brass("Trombone", 52), Some("2"));
        assert_eq!(brass("Flute", 72), None);
    }
}
