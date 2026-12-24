//! Lights what Producer just changed, so its work can be followed while the song plays.
use crate::{model::*, skin::*};
use eframe::egui::*;
use std::collections::{HashMap, HashSet};

const RISE: f64 = 0.1;
const HOLD: f64 = 0.6;
const FADE: f64 = 1.3;
/// Edits made together light up along the song, over at most this long.
const SWEEP: f64 = 0.9;
/// How long the way to an edit out of view stays on screen.
const POINTER: f64 = 6.;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Mark {
    Track(u64),
    Clip(u64),
    Note(u64, u8, u32),
    Lane(u64, AutomationTarget),
    /// Level, pan, effects or sound of a track.
    Mix(u64),
    Master,
    Cue(u32),
    Tempo,
    Meter,
}
impl Mark {
    pub(crate) fn note(clip: &Clip, n: &Note) -> Self {
        Self::Note(clip.id.0, n.pitch, n.start.to_bits())
    }
}

/// Something that is no longer in the song, drawn a little longer where it was.
pub(crate) struct Gone {
    pub track: u64,
    /// The clip a note was in. None for a whole clip.
    pub clip: Option<u64>,
    pub pitch: u8,
    pub start: f32,
    pub length: f32,
}

#[derive(Clone)]
pub(crate) enum Place {
    Clip { track: u64, start: f32, end: f32 },
    Mixer(Option<u64>),
}

#[derive(Default)]
pub(crate) struct Glow {
    now: f64,
    marks: HashMap<Mark, f64>,
    gone: Vec<(f64, Gone)>,
    places: Vec<Place>,
    label: String,
    shown: f64,
}

fn strength(age: f64) -> f32 {
    if age < 0. {
        0.
    } else if age < RISE {
        (age / RISE) as f32
    } else {
        (1. - (age - HOLD) / FADE).clamp(0., 1.) as f32
    }
}

impl Glow {
    /// Call once per frame, before anything asks for a level.
    pub(crate) fn tick(&mut self, ctx: &Context) {
        self.now = ctx.input(|i| i.time);
        let now = self.now;
        self.marks.retain(|_, at| now - *at < HOLD + FADE);
        self.gone.retain(|(at, _)| now - *at < HOLD + FADE);
        if !self.marks.is_empty() || !self.gone.is_empty() {
            ctx.request_repaint();
        } else if !self.places.is_empty() {
            if now - self.shown > POINTER {
                self.places.clear();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
    }
    pub(crate) fn level(&self, mark: Mark) -> f32 {
        self.marks
            .get(&mark)
            .map_or(0., |at| strength(self.now - at))
    }
    pub(crate) fn gone(&self) -> impl Iterator<Item = (&Gone, f32)> {
        self.gone.iter().map(|(at, g)| (g, strength(self.now - at)))
    }
    /// Where the newest edits are, and what to call them.
    pub(crate) fn places(&self) -> (&[Place], &str) {
        (&self.places, &self.label)
    }
    pub(crate) fn arrive(&mut self) {
        self.places.clear();
    }

    /// Compares the song before and after Producer's newest edits.
    pub(crate) fn follow(&mut self, old: &Project, new: &Project) {
        let mut marks: Vec<(f32, Mark)> = vec![];
        let mut gone = vec![];
        let mut places = vec![];
        let mut mixer = vec![];
        let mut label = None;
        let tracks: HashMap<_, _> = old.tracks.iter().map(|t| (t.id.0, t)).collect();
        for t in &new.tracks {
            let id = t.id.0;
            let was = tracks.get(&id).copied();
            if was == Some(t) {
                continue;
            }
            let Some(was) = was else {
                marks.push((0., Mark::Track(id)));
                for c in t.clips.iter() {
                    marks.push((c.start, Mark::Clip(c.id.0)));
                    places.push((c.start, id, c.end()));
                }
                label.get_or_insert_with(|| t.name.clone());
                continue;
            };
            let clips: HashMap<_, _> = was.clips.iter().map(|c| (c.id.0, c)).collect();
            let kept: HashSet<_> = t.clips.iter().map(|c| c.id.0).collect();
            for c in t.clips.iter() {
                let before = clips.get(&c.id.0).copied();
                if before == Some(c) {
                    continue;
                }
                marks.push((c.start, Mark::Clip(c.id.0)));
                places.push((c.start, id, c.end()));
                if let Some(before) = before {
                    notes(before, c, id, &mut marks, &mut gone);
                }
            }
            for c in was.clips.iter().filter(|c| !kept.contains(&c.id.0)) {
                gone.push(Gone {
                    track: id,
                    clip: None,
                    pitch: 0,
                    start: c.start,
                    length: c.length,
                });
                places.push((c.start, id, c.end()));
            }
            for lane in t.automation.lanes() {
                if was.automation.lane(lane.target) != Some(lane) {
                    marks.push((0., Mark::Lane(id, lane.target)));
                }
            }
            let mut rest = was.clone();
            rest.clips = t.clips.clone();
            rest.automation = t.automation.clone();
            if rest != *t {
                marks.push((0., Mark::Mix(id)));
                mixer.push(Some(id));
            }
            label.get_or_insert_with(|| t.name.clone());
        }
        let cues: HashSet<_> = old
            .cues
            .iter()
            .map(|c| (c.start.to_bits(), c.text.as_str(), c.words.len()))
            .collect();
        for c in new.cues.iter() {
            if !cues.contains(&(c.start.to_bits(), c.text.as_str(), c.words.len())) {
                marks.push((c.start, Mark::Cue(c.start.to_bits())));
            }
        }
        if (old.bpm, &old.tempo) != (new.bpm, &new.tempo) {
            marks.push((0., Mark::Tempo));
        }
        if old.meter != new.meter {
            marks.push((0., Mark::Meter));
        }
        let master = u64::MAX;
        for lane in new.master_automation.lanes() {
            if old.master_automation.lane(lane.target) != Some(lane) {
                marks.push((0., Mark::Lane(master, lane.target)));
                label.get_or_insert_with(|| "Master".into());
            }
        }
        if (old.master_db, &old.master_fx) != (new.master_db, &new.master_fx) {
            marks.push((0., Mark::Master));
            mixer.push(None);
            label.get_or_insert_with(|| "Master".into());
        }
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = marks.len() as f64;
        let sweep = (0.04 * n).min(SWEEP);
        for (i, (_, mark)) in marks.into_iter().enumerate() {
            self.marks.insert(mark, self.now + sweep * i as f64 / n);
        }
        let now = self.now;
        self.gone.extend(gone.into_iter().map(|g| (now, g)));
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.places = places
            .iter()
            .map(|&(start, track, end)| Place::Clip { track, start, end })
            .collect();
        self.label = if let Some((start, track, _)) = places.first() {
            let name = new
                .tracks
                .iter()
                .find(|t| t.id.0 == *track)
                .map_or("", |t| &t.name);
            format!("{name} · bar {}", new.meter.bar_at(*start))
        } else {
            self.places = mixer.into_iter().map(Place::Mixer).collect();
            format!("{} · mixer", label.unwrap_or_default())
        };
        self.shown = now;
    }
}

fn notes(old: &Clip, new: &Clip, track: u64, marks: &mut Vec<(f32, Mark)>, gone: &mut Vec<Gone>) {
    let key = |n: &Note| {
        (
            n.pitch,
            n.start.to_bits(),
            n.duration.to_bits(),
            n.velocity.to_bits(),
        )
    };
    let was: HashSet<_> = old.notes.iter().map(key).collect();
    let is: HashSet<_> = new.notes.iter().map(key).collect();
    for n in new.notes.iter().filter(|n| !was.contains(&key(n))) {
        marks.push((new.start + n.start, Mark::note(new, n)));
    }
    for n in old.notes.iter().filter(|n| !is.contains(&key(n))) {
        gone.push(Gone {
            track,
            clip: Some(new.id.0),
            pitch: n.pitch,
            start: n.start,
            length: n.duration,
        });
    }
}

/// A light over something that changed, strongest at its edge.
pub(crate) fn light(p: &Painter, r: Rect, radius: f32, level: f32) {
    if level <= 0. {
        return;
    }
    let ink = VIOLET.lerp_to_gamma(FG, 0.45);
    p.rect_filled(r, radius, ink.gamma_multiply(0.24 * level));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1.6_f32, ink.gamma_multiply(level)),
        StrokeKind::Inside,
    );
    p.rect_stroke(
        r.expand(1.5),
        radius + 1.5,
        Stroke::new(3_f32, ink.gamma_multiply(0.26 * level)),
        StrokeKind::Outside,
    );
}
/// The outline of something Producer removed.
pub(crate) fn ghost(p: &Painter, r: Rect, radius: f32, level: f32) {
    p.rect_filled(r, radius, PINK.gamma_multiply(0.16 * level));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1.2_f32, PINK.gamma_multiply(0.75 * level)),
        StrokeKind::Inside,
    );
}

#[test]
fn only_what_changed_lights_up_and_then_it_fades() {
    let old = Project::demo();
    let mut new = old.clone();
    let clip = {
        let c = &mut new.tracks[0].clips[0];
        c.notes[0].pitch += 1;
        c.id.0
    };
    new.tracks[1].volume_db -= 3.;
    let (removed, mixed) = (new.tracks[2].id.0, new.tracks[1].id.0);
    new.tracks[2].clips.remove(0);
    new.bpm += 4.;
    let mut g = Glow::default();
    g.follow(&old, &new);
    let lit = |g: &Glow, mark| g.marks.contains_key(&mark);
    assert!(lit(&g, Mark::Clip(clip)) && lit(&g, Mark::Mix(mixed)) && lit(&g, Mark::Tempo));
    assert!(!lit(&g, Mark::Meter) && !lit(&g, Mark::Mix(removed)));
    let notes = g.marks.keys().filter(|m| matches!(m, Mark::Note(..)));
    assert_eq!(notes.count(), 1);
    assert_eq!(g.gone.len(), 2, "the old note and the removed clip");
    assert!(g.places().1.contains("bar 1"));
    assert_eq!((strength(-0.1), strength(0.3), strength(9.)), (0., 1., 0.));
    // Nothing keeps repainting once the light is out.
    let ctx = Context::default();
    let frame = |g: &mut Glow, time| {
        let _ = ctx.run(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| g.tick(ctx),
        );
    };
    frame(&mut g, 0.5);
    assert!(g.level(Mark::Tempo) > 0.);
    frame(&mut g, 4.);
    assert!(g.marks.is_empty() && g.gone.is_empty() && !g.places.is_empty());
    frame(&mut g, 7.);
    assert!(g.places.is_empty());
}
