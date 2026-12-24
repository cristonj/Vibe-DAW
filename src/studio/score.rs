//! Parts, transposition and reading options belong to a project tab, never to the mix.
use super::*;
mod chords;
mod follow;
mod hands;
mod layout;
mod listen;
mod music;
mod page;
mod reading;
pub(crate) use reading::inspect_score;
mod rhythm;
pub(crate) mod sheet;
mod window;
const GRIDS: [i32; 4] = [24, 12, 6, 3];
pub(super) mod xml;
use crate::model::{KeyChange, MeterMap, SharedList, Signature};
use music::*;
use rhythm::*;
pub(super) use {sheet::save_pdf, xml::save};
const PAGE_BARS: u32 = 2048;
const ZOOM: [f32; 2] = [0.25, 2.];

#[derive(Clone)]
pub(super) struct Score {
    page: u32,
    open: bool,
    parts: Vec<Part>,
    first: u32,
    last: u32,
    /// The shortest written note, in ticks.
    grid: i32,
    thirds: bool,
    concert: bool,
    names: bool,
    fingers: bool,
    /// Chord diagrams over guitar parts.
    chords: bool,
    muted: bool,
    paper: bool,
    scale: f32,
    follow: bool,
    /// Every beat takes the same room, so the marker keeps one speed.
    even: bool,
    /// Pages as they print, or one long line.
    pages: bool,
    setup: sheet::Setup,
    /// The sidebar shows what is written on the page, or the parts.
    titles: bool,
    focus: usize,
    markers: bool,
    engraving: layout::Engraving,
}
impl Score {
    /// Called from the Connect worker. Use the engraved fingerings, including the
    /// score's eight-bar rule for repeated shapes.
    pub(super) fn phone_chords(&mut self, p: &Project) -> anyhow::Result<Vec<serde_json::Value>> {
        use serde_json::json;
        use std::time::{Duration, Instant};

        anyhow::ensure!(
            self.last - self.first < PAGE_BARS,
            "Choose a shorter section for chord diagrams."
        );
        if !self.active(p).any(|(part, _)| part.instrument == "Guitar") {
            // A piano chord has a name but no guitar fingering. Use the same
            // quantized onsets as the printed score, ignoring tied continuations.
            let mut events = vec![];
            for (part, t) in self
                .active(p)
                .filter(|(part, _)| part.clef != Clef::Percussion)
            {
                let bars = measures(p, t, false, self.first, self.last, self);
                for (i, bar) in bars.iter().enumerate() {
                    let number = self.first + i as u32;
                    let flat = fifths(
                        p.key_at(p.meter.bar_start(number)),
                        part.shift(self.concert),
                    ) < 0;
                    for slice in bar {
                        let mut notes: Vec<_> = slice
                            .notes
                            .iter()
                            .filter(|n| n.start == slice.at)
                            .map(|n| n.midi)
                            .collect();
                        if notes.len() < 3 {
                            continue;
                        }
                        notes.sort_unstable();
                        if let Some(name) = chords::name(&notes, flat) {
                            events.push((number, slice.at, name));
                            anyhow::ensure!(
                                events.len() <= 4096,
                                "Choose fewer parts to show chords."
                            );
                        }
                    }
                }
            }
            events.sort();
            events.dedup();
            return Ok(events
                .into_iter()
                .map(|(bar, _, name)| json!({"bar":bar,"name":name}))
                .collect());
        }
        self.chords = true;
        let started = Instant::now();
        let page = loop {
            if let Some(page) = layout::page(p, self, self.first, self.last) {
                break page;
            }
            anyhow::ensure!(
                started.elapsed() < Duration::from_secs(15),
                "Score took too long. Choose fewer tracks."
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut chords = vec![];
        for (i, bar) in page.bars.iter().enumerate() {
            let mut events = vec![];
            for row in &page.rows {
                for staff in &row.staves {
                    for (tick, d) in staff.chords(i) {
                        let mut entry = json!({"bar":bar.number,"name":d.title()});
                        if !d.again {
                            let strings: Vec<_> = d
                                .strings
                                .iter()
                                .map(|h| h.map(|h| (h.fret, h.finger)))
                                .collect();
                            entry["shape"] = json!({"base":d.base,"rows":d.rows,"open":staff.open,"strings":strings,"barre":d.barre()});
                        }
                        events.push((*tick, entry));
                        anyhow::ensure!(
                            events.len() + chords.len() <= 4096,
                            "Choose fewer parts for chord diagrams."
                        );
                    }
                }
            }
            events.sort_by_key(|event| event.0);
            chords.extend(events.into_iter().map(|(_, entry)| entry));
        }
        Ok(chords)
    }

    pub(super) fn new(p: &Project) -> Self {
        Self {
            page: 0,
            open: true,
            parts: vec![],
            first: 1,
            last: p.meter.bar_before(p.beats()),
            grid: 6,
            thirds: true,
            concert: true,
            names: false,
            fingers: false,
            chords: false,
            muted: false,
            paper: false,
            scale: 0.85,
            follow: true,
            even: false,
            pages: false,
            setup: Default::default(),
            titles: false,
            focus: 0,
            markers: true,
            engraving: Default::default(),
        }
    }
    pub(super) fn sync(&mut self, p: &Project) {
        if self.parts.len() != p.tracks.len()
            || self
                .parts
                .iter()
                .zip(&p.tracks)
                .any(|(a, t)| a.id != t.id.0)
        {
            let old = std::mem::take(&mut self.parts);
            self.parts = p
                .tracks
                .iter()
                .map(|t| {
                    old.iter()
                        .find(|a| a.id != 0 && a.id == t.id.0)
                        .cloned()
                        .unwrap_or_else(|| Part::new(t))
                })
                .collect();
        }
        self.focus = self.focus.min(self.parts.len().saturating_sub(1));
        let end = p.meter.bar_before(p.beats());
        self.first = self.first.clamp(1, end);
        self.last = self.last.clamp(self.first, end);
    }
    fn active<'a>(&'a self, p: &'a Project) -> impl Iterator<Item = (&'a Part, &'a Track)> {
        self.parts
            .iter()
            .zip(&p.tracks)
            .filter(|(part, _)| part.on)
            .map(|(part, t)| (part, part.heard.as_ref().map_or(t, |r| &r.track)))
            .filter(|(_, t)| has_notes(t))
    }
    /// Reads the notes of recordings that are switched on. The interface polls
    /// and never waits. Export and phones wait on their own threads.
    pub(super) fn listen(&mut self, p: &Project, wait: bool) {
        let clock = p.clock();
        for (part, t) in self.parts.iter_mut().zip(&p.tracks) {
            listen::update(part, p, t, &clock, self.muted, wait);
        }
    }
    /// Shows exactly these tracks and reads their recordings. Blocks.
    /// Returns whether any of them has notes.
    pub(super) fn only(&mut self, p: &Project, tracks: &[usize]) -> bool {
        for (i, part) in self.parts.iter_mut().enumerate() {
            part.on = tracks.contains(&i);
        }
        self.listen(p, true);
        self.active(p).next().is_some()
    }
    /// Picks what to show first: the current track, or the first with notes.
    pub(super) fn start(&mut self, p: &Project, current: Option<usize>) {
        let find = |f: &dyn Fn(&Track) -> bool| p.tracks.iter().position(f);
        self.focus = current
            .filter(|&i| p.tracks.get(i).is_some_and(|t| readable(p, t)))
            .or_else(|| find(&has_notes))
            .or_else(|| find(&|t| readable(p, t)))
            .unwrap_or(0);
        if let (Some(part), Some(t)) = (self.parts.get_mut(self.focus), p.tracks.get(self.focus))
            && !has_notes(t)
        {
            part.on = true;
        }
    }
    fn empty(&self, p: &Project) -> String {
        let on = || {
            self.parts
                .iter()
                .zip(&p.tracks)
                .filter(|(part, t)| part.on && readable(p, t))
        };
        if let Some((_, t)) = on().find(|(part, _)| part.listening) {
            format!("Listening to {}…", t.name)
        } else if let Some((_, t)) = on().next() {
            format!(
                "Vibe heard no clear notes in {}. Noise and full mixes are hard to write down.",
                t.name
            )
        } else {
            "Choose a track.".into()
        }
    }
    pub(super) fn range(&mut self, p: &Project, a: f32, b: f32) {
        self.first = p.meter.bar_at(a);
        self.last = p.meter.bar_before(b);
        self.sync(p)
    }
    /// Ten percent at a time, and five once the page is small.
    fn zoom(&mut self, way: f32) {
        let small = self.scale + way * 0.01 < 0.5;
        let step = if small { 0.05 } else { 0.1 };
        let next = ((self.scale / step).round() + way) * step;
        self.scale = next.clamp(ZOOM[0], ZOOM[1]);
    }
}
fn has_notes(t: &Track) -> bool {
    t.clips.iter().any(|c| !c.notes.is_empty())
}
/// MIDI, or a recording whose notes can be heard.
pub(super) fn readable(p: &Project, t: &Track) -> bool {
    has_notes(t) || listen::has_recording(p, t)
}
impl Studio {
    fn score_id(&self) -> Id {
        Id::new(("sheet music", self.workspace.id))
    }
    pub(super) fn score_shown(&self, ctx: &Context) -> bool {
        ctx.data(|d| d.get_temp::<Score>(self.score_id()))
            .is_some_and(|opt| opt.open)
    }
    pub(super) fn close_score(&self, ctx: &Context) {
        ctx.data_mut(|d| {
            if let Some(mut opt) = d.get_temp::<Score>(self.score_id()) {
                opt.open = false;
                d.insert_temp(self.score_id(), opt);
            }
        });
    }
    pub(crate) fn open_score(&self, ctx: &Context) {
        let id = self.score_id();
        ctx.data_mut(|d| {
            let opt = d.get_temp_mut_or_insert_with(id, || Score::new(&self.project));
            opt.sync(&self.project);
            opt.open = true;
            opt.start(&self.project, Some(self.track));
            if let Some((a, b)) = self.selected_range {
                opt.range(&self.project, a, b)
            }
        });
    }
}
