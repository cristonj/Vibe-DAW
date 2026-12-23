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
const GRIDS: [i32; 4] = [24, 12, 6, 3];
pub(super) mod xml;
use crate::model::{KeyChange, MeterMap, SharedList, Signature};
use music::*;
use rhythm::*;
pub(super) use xml::save;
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
    fn controls(&mut self, ui: &mut Ui, s: &Studio) {
        let p = &s.project;
        let end = p.meter.bar_before(p.beats());
        ui.ink_menu_button("Section", |ui| {
            if ui.ink_button("Whole song").clicked() {
                self.first = 1;
                self.last = end;
                ui.close()
            }
            if let Some((a, b)) = s.selected_range
                && ui.ink_button("Selected bars").clicked()
            {
                self.range(p, a, b);
                ui.close()
            }
            if ui.ink_button("Loop range").clicked() {
                self.range(p, p.loop_start, p.loop_end);
                ui.close()
            }
            if let Some(c) = s.selected()
                && ui.ink_button("Current clip").clicked()
            {
                self.range(p, c.start, c.end());
                ui.close()
            }
            ui.separator();
            ScrollArea::vertical().max_height(235.).show(ui, |ui| {
                let mut cues: Vec<_> = p
                    .cues
                    .iter()
                    .filter(|c| !c.lyric && c.start < p.beats())
                    .collect();
                cues.sort_by(|a, b| a.start.total_cmp(&b.start));
                for (i, c) in cues.iter().enumerate() {
                    if ui
                        .ink_button(format!("{}   {}", p.meter.bar_at(c.start), c.text))
                        .clicked()
                    {
                        let to = if c.length > 0. {
                            c.start + c.length
                        } else {
                            cues.get(i + 1).map_or(p.beats(), |n| n.start)
                        };
                        self.range(p, c.start, to);
                        ui.close();
                    }
                }
            });
        });
        label(ui, "Bars");
        ui.add(number_key(DragValue::new(&mut self.first).range(1..=end)));
        self.last = self.last.max(self.first);
        label(ui, "to");
        ui.add(number_key(
            DragValue::new(&mut self.last).range(self.first..=end),
        ));
        ui.separator();
        ui.ink_menu_button(format!("Grid  1/{}", 96 / self.grid), |ui| {
            for i in GRIDS {
                if ui
                    .ink_selectable_value(&mut self.grid, i, format!("1/{}", 96 / i))
                    .clicked()
                {
                    ui.close()
                }
            }
            ui.separator();
            ui.add(switch(&mut self.thirds, "Triplets", MINT))
                .on_hover_text("Beats played in thirds are written as triplets.");
        });
        let last_page = (self.last - self.first) / PAGE_BARS;
        self.page = self.page.min(last_page);
        if last_page > 0 {
            let mut page = self.page + 1;
            ui.add(number_key(
                DragValue::new(&mut page)
                    .prefix("Page ")
                    .range(1..=last_page + 1),
            ));
            self.page = page - 1;
        }
        ui.ink_menu_button("Display", |ui| {
            for (name, toggle) in [
                ("Concert pitch", &mut self.concert),
                ("Note names", &mut self.names),
                ("Fingering", &mut self.fingers),
                ("Chord diagrams", &mut self.chords),
                ("Section markers", &mut self.markers),
                ("Include muted clips", &mut self.muted),
                ("Light paper", &mut self.paper),
                ("Follow playback", &mut self.follow),
            ] {
                ui.add(switch(toggle, name, MINT));
            }
        });
        if ui.ink_button("−").clicked() {
            self.zoom(-1.)
        }
        if ui
            .ink_button(format!("{:.0}%", self.scale * 100.))
            .clicked()
        {
            self.scale = 1.
        }
        if ui.ink_button("+").clicked() {
            self.zoom(1.)
        }
    }
    /// Ten percent at a time, and five once the page is small.
    fn zoom(&mut self, way: f32) {
        let small = self.scale + way * 0.01 < 0.5;
        let step = if small { 0.05 } else { 0.1 };
        let next = ((self.scale / step).round() + way) * step;
        self.scale = next.clamp(ZOOM[0], ZOOM[1]);
    }
    fn sidebar(&mut self, ui: &mut Ui, s: &Studio) {
        let reads = |t: &Track| readable(&s.project, t);
        ui.horizontal(|ui| {
            for label in ["All", "Only current", "Selected"] {
                let enabled = match label {
                    "Selected" => s
                        .clips_selected
                        .iter()
                        .any(|(i, _)| s.project.tracks.get(*i).is_some_and(reads)),
                    "Only current" => s.project.tracks.get(s.track).is_some_and(reads),
                    _ => true,
                };
                if ui
                    .add_enabled(enabled, InkButton::new(label))
                    .on_hover_text(if label == "Selected" {
                        "Tracks with selected clips"
                    } else {
                        label
                    })
                    .clicked()
                {
                    for (i, a) in self.parts.iter_mut().enumerate() {
                        a.on = match label {
                            "All" => true,
                            "Selected" => s.clips_selected.iter().any(|&(j, _)| i == j),
                            _ => s.track == i,
                        };
                    }
                    self.focus = self
                        .parts
                        .iter()
                        .zip(&s.project.tracks)
                        .position(|(a, t)| a.on && reads(t))
                        .unwrap_or(0);
                }
            }
        });
        let available = ui.available_height();
        ScrollArea::vertical()
            .id_salt("parts")
            .max_height((available - 247.).max(86.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, (part, t)) in self.parts.iter_mut().zip(&s.project.tracks).enumerate() {
                    if !reads(t) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add(switch(&mut part.on, "", tint(t.tint, color(i))))
                            .changed()
                        {
                            self.focus = i
                        }
                        let name = InkButton::selectable(self.focus == i, &t.name)
                            .min_size(vec2(ui.available_width(), 28.))
                            .truncate();
                        let hit = ui
                            .with_layout(Layout::top_down_justified(Align::Min), |ui| ui.add(name))
                            .inner;
                        if hit.on_hover_text(&t.name).clicked() {
                            self.focus = i;
                        }
                    });
                    if !has_notes(t) {
                        ui.horizontal(|ui| {
                            ui.add_space(50.);
                            let text = match &part.heard {
                                _ if !part.on => "Recording",
                                _ if part.listening => "Listening…",
                                Some(r) if !has_notes(&r.track) => "No clear notes",
                                _ => "Recording",
                            };
                            ui.label(RichText::new(text).size(12.).color(DIM));
                        });
                    }
                }
            });
        ui.separator();
        let Some(part) = self.parts.get_mut(self.focus) else {
            return;
        };
        if !reads(&s.project.tracks[self.focus]) {
            return;
        }
        label(ui, "Instrument");
        ui.ink_menu_button(
            if part.instrument.is_empty() {
                "Custom".to_string()
            } else {
                part.instrument.clone()
            },
            |ui| {
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for &(name, clef, shift) in PARTS {
                        if ui.ink_selectable(part.instrument == name, name).clicked() {
                            part.set_instrument(name, clef, shift);
                            ui.close()
                        }
                    }
                });
            },
        );
        if !PARTS
            .iter()
            .any(|p| p.0 == part.instrument && p.0 != "Custom")
        {
            field(ui, &mut part.instrument, 175., 48);
        }
        ui.horizontal(|ui| {
            label(ui, "Clef");
            ui.ink_menu_button(part.clef.info().0, |ui| {
                for clef in CLEFS {
                    if ui
                        .ink_selectable_value(&mut part.clef, clef, clef.info().0)
                        .clicked()
                    {
                        part.auto = false;
                        ui.close();
                    }
                }
            });
        });
        let tunings = hands::tunings(&part.instrument);
        if !tunings.is_empty() {
            ui.horizontal(|ui| {
                label(ui, "Show");
                ui.ink_menu_button(part.view.name(), |ui| {
                    for view in View::ALL {
                        if ui
                            .ink_selectable_value(&mut part.view, view, view.name())
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
            });
            if part.instrument == "Guitar" {
                ui.add(switch(&mut self.chords, "Chord diagrams", MINT))
                    .on_hover_text("Where to put your fingers whenever the chord changes.");
            }
            ui.horizontal(|ui| {
                label(ui, "Tuning");
                let name = part.tuning.map_or("Automatic", |i| tunings[i].name);
                ui.ink_menu_button(name, |ui| {
                    if ui
                        .ink_selectable_value(&mut part.tuning, None, "Automatic")
                        .on_hover_text("The simplest tuning that reaches every note")
                        .clicked()
                    {
                        ui.close();
                    }
                    for (i, t) in tunings.iter().enumerate() {
                        if ui
                            .ink_selectable_value(&mut part.tuning, Some(i), t.name)
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            label(ui, "Written pitch");
            ui.add(number_key(
                DragValue::new(&mut part.shift)
                    .range(-36..=36)
                    .suffix(" st"),
            ));
        });
        ui.add(switch(&mut self.concert, "Concert pitch", MINT))
            .on_hover_text(
                "Off shows written pitches for transposing instruments. Playback is unchanged.",
            );
        let Some(guide) = hands::guide(&part.instrument) else {
            return;
        };
        if tunings.is_empty() || part.view == View::Notes {
            ui.add(switch(&mut self.fingers, "Fingering", MINT));
        }
        if self.fingers || !tunings.is_empty() && part.view != View::Notes {
            ui.label(RichText::new(guide).size(12.).color(DIM));
        }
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
    pub(super) fn score_window(&mut self, ctx: &Context) {
        let id = self.score_id();
        if self.capture_target("score") {
            self.open_score(ctx);
            // `VIBE_CHORDS` is the first bar to show with chord diagrams.
            let bar = std::env::var("VIBE_CHORDS").ok();
            if let Some(bar) = bar.and_then(|bar| bar.parse().ok()) {
                ctx.data_mut(|d| {
                    let opt = d.get_temp_mut_or_insert_with(id, || Score::new(&self.project));
                    (opt.chords, opt.first) = (true, bar);
                });
            }
        }
        let Some(mut opt) = ctx.data(|d| d.get_temp::<Score>(id)).filter(|o| o.open) else {
            return;
        };
        opt.sync(&self.project);
        opt.listen(&self.project, showcase::heard());
        if opt.parts.iter().any(|part| part.listening) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut open = true;
        let size = (ctx.screen_rect().size() - vec2(70., 108.)).max(vec2(320., 225.));
        Window::new("Sheet music")
            .id(id.with("window"))
            .open(&mut open)
            .default_size(size.min(vec2(1290., 820.)))
            .min_size(vec2(460., 360.).min(size))
            .max_size(size)
            .default_pos(
                ctx.screen_rect().center() - size.min(vec2(1290., 820.)) * 0.5 - vec2(14., 34.),
            )
            .frame(Frame::window(&ctx.style()).fill(PANEL).inner_margin(14.))
            .show(ctx, |ui| {
                ui.set_min_size(ui.available_size().min(size));
                let n = opt.active(&self.project).count();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .ink_button(if self.playing { "Pause" } else { "Play" })
                        .clicked()
                    {
                        if !self.playing
                            && !(opt.first..=opt.last)
                                .contains(&self.project.meter.bar_at(self.beat))
                        {
                            self.seek(self.project.meter.bar_start(opt.first))
                        }
                        self.play()
                    }
                    opt.controls(ui, self);
                    if ui
                        .add_enabled(
                            n > 0 && self.file_job.is_none(),
                            InkButton::new("Export MusicXML"),
                        )
                        .clicked()
                    {
                        let options = opt.clone();
                        self.ask_path(
                            dialog("MusicXML", "musicxml", &self.project.name),
                            move |s, path| {
                                s.export_score(path, options);
                                Ok(())
                            },
                        );
                    }
                });
                ui.separator();
                let rect = ui.available_rect_before_wrap();
                let (side, page) = rect.split_left_right_at_x(rect.left() + 234.);
                ui.scope_builder(
                    UiBuilder::new().max_rect(side.shrink2(vec2(6., 0.))),
                    |ui| {
                        ui.spacing_mut().button_padding.x = 6.;
                        ui.spacing_mut().item_spacing.x = 5.;
                        ScrollArea::vertical()
                            .id_salt("part options")
                            .show(ui, |ui| opt.sidebar(ui, self));
                    },
                );
                ui.scope_builder(UiBuilder::new().max_rect(page), |ui| {
                    if n == 0 {
                        let text = opt.empty(&self.project);
                        ui.centered_and_justified(|ui| label(ui, &text));
                    } else if let Some(b) =
                        page::show(ui, &self.project, &opt, self.beat, self.playing)
                    {
                        self.seek(b)
                    }
                });
                ui.allocate_rect(rect, Sense::hover());
            });
        opt.open = open;
        ctx.data_mut(|d| d.insert_temp(id, opt));
    }
}
