//! A long take can need seconds to stretch or retune in full. Live playback
//! starts with only the part around the playhead, which takes milliseconds,
//! and the finished recording replaces it when the background render is done.
use super::*;
use crate::dsp::stretch::Plan;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// How often to look for finished renders while any are outstanding.
pub(super) const POLL: Duration = Duration::from_millis(12);
/// Seconds to render ahead, and how close to the edge playback may get.
// A short first window serves the gesture. If the take still needs
// rendering as we approach its edge, amortize further work over longer spans.
const FIRST: f64 = 0.6;
const AHEAD: f64 = 2.5;
const MARGIN: f64 = 0.25;
/// The queue holds audio that is rendered but not heard yet, and an edit can
/// land slightly behind it.
const BEHIND: f64 = 0.1;

#[derive(PartialEq)]
pub(super) struct Windows {
    pub(super) count: usize,
    ranges: Vec<Range<usize>>,
}
impl Windows {
    pub(super) fn read(&self, frames: &[Frame], index: usize) -> Frame {
        let mut base = 0;
        for r in &self.ranges {
            if r.contains(&index) {
                return frames[base + (index - r.start)];
            }
            base += r.len();
        }
        [0.; 2]
    }
    /// The packed frames of `part`, when one window holds all of it.
    pub(super) fn slice<'a>(&self, frames: &'a [Frame], part: Range<usize>) -> Option<&'a [Frame]> {
        let mut base = 0;
        for r in &self.ranges {
            if r.start <= part.start && r.end >= part.end {
                return frames.get(base + part.start - r.start..base + part.end - r.start);
            }
            base += r.len();
        }
        None
    }
}

struct Draft {
    plan: Plan,
    start: f32,
    length: f32,
    recording: Recording,
}
pub(super) struct Drafts {
    pub(super) beat: f32,
    pub(super) cycle: Option<(f32, f32)>,
    /// The track being compiled.
    pub(super) track: usize,
    tracks: Box<[HashMap<u64, Draft>]>,
}

/// The parts of a recording that sound within `ahead` seconds of the playhead,
/// including those just after the loop starts over.
fn needed(
    r: &Recording,
    (start, length): (f32, f32),
    (beat, cycle): (f32, Option<(f32, f32)>),
    clock: &Clock,
    ahead: f64,
) -> Vec<Range<usize>> {
    let begin = clock.seconds(start as f64);
    let end = clock.seconds((start + length) as f64);
    let mut parts: Vec<Range<usize>> = vec![];
    let mut add = |from: f64, to: f64| {
        let (from, to) = (from.max(begin), to.min(end));
        if from < to {
            parts.extend(r.heard(from - begin, to - begin));
        }
    };
    let now = clock.seconds(beat as f64);
    add(now - BEHIND, now + ahead);
    if let Some((first, last)) = cycle
        && clock.seconds(last as f64) < now + ahead
    {
        let first = clock.seconds(first as f64);
        add(first, first + ahead);
    }
    parts.retain(|p| !p.is_empty());
    parts.sort_by_key(|p| p.start);
    let mut merged: Vec<Range<usize>> = vec![];
    for p in parts {
        match merged.last_mut() {
            Some(last) if p.start <= last.end => last.end = last.end.max(p.end),
            _ => merged.push(p),
        }
    }
    merged
}
impl Drafts {
    pub(super) fn new(beat: f32) -> Self {
        Self {
            beat,
            cycle: None,
            track: 0,
            tracks: (0..MAX_TRACKS).map(|_| HashMap::new()).collect(),
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.tracks.iter().all(HashMap::is_empty)
    }
    /// Keeps each draft with its track when tracks move.
    pub(super) fn follow(&mut self, from: &[Option<usize>]) {
        if self.is_empty() {
            return;
        }
        let mut old = std::mem::replace(
            &mut self.tracks,
            (0..MAX_TRACKS).map(|_| HashMap::new()).collect(),
        );
        for (to, &index) in from.iter().enumerate() {
            if let Some(i) = index {
                self.tracks[to] = std::mem::take(&mut old[i]);
            }
        }
    }
    fn covers(&self, d: &Draft, clock: &Clock) -> bool {
        let place = (d.start, d.length);
        needed(&d.recording, place, (self.beat, self.cycle), clock, MARGIN)
            .iter()
            .all(|p| {
                d.recording
                    .windows
                    .as_ref()
                    .unwrap()
                    .ranges
                    .iter()
                    .any(|r| r.start <= p.start && r.end >= p.end)
            })
    }
    pub(super) fn any_due(&self, clock: &Clock) -> bool {
        (0..MAX_TRACKS).any(|i| self.due(i, clock))
    }
    /// Whether a draft on this track is finished, or close to running out.
    pub(super) fn due(&self, track: usize, clock: &Clock) -> bool {
        self.tracks[track]
            .values()
            .any(|d| d.plan.poll().is_some() || !self.covers(d, clock))
    }
    pub(super) fn retain_clips(&mut self, t: &Track) {
        let prior = &mut self.tracks[self.track];
        if prior.is_empty() {
            return;
        }
        if t.disabled || t.frozen.is_some() {
            prior.clear();
            return;
        }
        let keep: HashSet<_> = t
            .clips
            .iter()
            .filter(|c| !c.muted && c.sample.is_some())
            .map(|c| c.id.0)
            .collect();
        prior.retain(|id, _| keep.contains(id));
    }
    pub(super) fn recording(&mut self, sample: &Arc<Sample>, c: &Clip, clock: &Clock) -> Recording {
        let (track, place) = (self.track, (c.start, c.length));
        let last = self.tracks[track].remove(&c.id.0);
        let Some(plan) = Plan::new(sample, c, clock) else {
            return Recording::prepared(crate::dsp::stretch::prepared(sample, c, clock), c);
        };
        let prior = last.as_ref().filter(|d| d.plan == plan);
        if let Some(done) = prior.map_or_else(|| plan.cached(), |d| d.plan.poll()) {
            return Recording::prepared(plan.with(done), c);
        }
        let extending = prior.is_some_and(|d| {
            d.recording
                .windows
                .as_ref()
                .is_some_and(|w| !w.ranges.is_empty())
        });
        let count = plan.frames();
        let make = |audio| Recording::with_length(plan.with(Some(audio)), c, count);
        if let Some(mut d) = last
            && d.plan == plan
        {
            let mut current = make(d.recording.sample.clone());
            current.windows = d.recording.windows.clone();
            d.recording = current.clone();
            (d.start, d.length) = place;
            if self.covers(&d, clock) {
                self.tracks[track].insert(c.id.0, d);
                return current;
            }
        }
        let mut shape = make(sample.clone());
        shape.windows = Some(Arc::new(Windows {
            count,
            ranges: vec![],
        }));
        let ahead = if extending { AHEAD } else { FIRST };
        let ranges = needed(&shape, place, (self.beat, self.cycle), clock, ahead);
        let Some(audio) = plan.draft(&ranges) else {
            return Recording::prepared(plan.with(None), c);
        };
        if let Some(done) = plan.poll() {
            return Recording::prepared(plan.with(done), c);
        }
        let mut recording = make(audio);
        recording.windows = Some(Arc::new(Windows { count, ranges }));
        self.tracks[track].insert(
            c.id.0,
            Draft {
                start: c.start,
                length: c.length,
                recording: recording.clone(),
                plan,
            },
        );
        recording
    }
}

#[test]
fn window_covers_interpolation_and_crossfade_across_loop() {
    let audio = Sample::transient((0..1000).map(|i| [i as f32; 2]).collect(), 1000);
    let mut c = Clip::new("loop", 0., 8.);
    c.repeat = true;
    let mut full = Recording::new(audio.clone(), &c);
    full.looped = Some((100., 700., 100.));
    let ranges = full.heard(0.65, 0.83);
    let frames = ranges
        .iter()
        .flat_map(|r| audio.frames[r.clone()].iter().copied())
        .collect();
    let mut draft = full.clone();
    draft.sample = Sample::sparse(frames, 1000);
    draft.windows = Some(Arc::new(Windows {
        count: 1000,
        ranges,
    }));
    for i in 1300..1660 {
        let t = i as f64 / 2000.;
        assert_eq!(draft.frame(t, 1.), full.frame(t, 1.));
    }
}
#[test]
fn window_covers_a_hard_loop_seam() {
    let audio = Sample::transient((0..1000).map(|i| [(i as f32).sin(); 2]).collect(), 1000);
    let mut c = Clip::new("loop", 0., 8.);
    c.repeat = true;
    let mut full = Recording::new(audio.clone(), &c);
    full.offset = 0.4;
    for looped in [None, Some((100., 700., 0.))] {
        full.looped = looped;
        // Just before the seam, across it and just after it.
        for (from, to) in [
            (0.6, 0.69),
            (0.65, 0.75),
            (0.701, 0.72),
            (0.98, 0.99),
            (1.001, 1.01),
        ] {
            let ranges = full.heard(from, to);
            let frames = ranges
                .iter()
                .flat_map(|r| audio.frames[r.clone()].iter().copied())
                .collect();
            let mut draft = full.clone();
            draft.sample = Sample::sparse(frames, 1000);
            draft.windows = Some(Arc::new(Windows {
                count: 1000,
                ranges,
            }));
            for i in 0..=((to - from) * 3000.) as usize {
                let t = from + i as f64 / 3000.;
                assert_eq!(draft.frame(t, 1.), full.frame(t, 1.), "{t}");
            }
        }
    }
}
