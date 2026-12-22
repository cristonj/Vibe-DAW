//! Parts, transposition and reading options belong to a project tab, never to the mix.
use super::*;
mod music;
mod page;
pub(super) mod xml;
use music::*;
pub(super) use xml::save;
const PAGE_BARS: u32 = 2048;

#[derive(Clone)]
pub(super) struct Score {
    page: u32,
    open: bool,
    parts: Vec<Part>,
    first: u32,
    last: u32,
    grid: i32,
    concert: bool,
    names: bool,
    fingers: bool,
    muted: bool,
    paper: bool,
    scale: f32,
    follow: bool,
    focus: usize,
    markers: bool,
}
impl Score {
    pub(super) fn new(p: &Project) -> Self {
        Self {
            page: 0,
            open: true,
            parts: vec![],
            first: 1,
            last: p.meter.bar_before(p.beats()),
            grid: 2,
            concert: true,
            names: false,
            fingers: false,
            muted: false,
            paper: false,
            scale: 0.85,
            follow: true,
            focus: 0,
            markers: true,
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
            .filter(|(part, t)| part.on && has_notes(t))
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
        ui.ink_menu_button(format!("Grid  1/{}", 32 / self.grid), |ui| {
            for i in [8, 4, 2, 1] {
                if ui
                    .ink_selectable_value(&mut self.grid, i, format!("1/{}", 32 / i))
                    .clicked()
                {
                    ui.close()
                }
            }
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
                ("Fingering hints", &mut self.fingers),
                ("Section markers", &mut self.markers),
                ("Include muted clips", &mut self.muted),
                ("Light paper", &mut self.paper),
                ("Follow playback", &mut self.follow),
            ] {
                ui.add(switch(toggle, name, MINT));
            }
        });
        if ui.ink_button("−").clicked() {
            self.scale = (self.scale - 0.1).max(0.65)
        }
        if ui
            .ink_button(format!("{:.0}%", self.scale * 100.))
            .clicked()
        {
            self.scale = 1.
        }
        if ui.ink_button("+").clicked() {
            self.scale = (self.scale + 0.1).min(2.)
        }
    }
    fn sidebar(&mut self, ui: &mut Ui, s: &Studio) {
        ui.horizontal(|ui| {
            for label in ["All", "Only current", "Selected"] {
                let enabled = match label {
                    "Selected" => s
                        .clips_selected
                        .iter()
                        .any(|(i, _)| s.project.tracks.get(*i).is_some_and(has_notes)),
                    "Only current" => s.project.tracks.get(s.track).is_some_and(has_notes),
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
                        .position(|(a, t)| a.on && has_notes(t))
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
                    if !has_notes(t) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add(switch(&mut part.on, "", tint(t.tint, color(i))))
                            .changed()
                        {
                            self.focus = i
                        }
                        if ui
                            .add_sized(
                                [ui.available_width(), 28.],
                                InkButton::selectable(self.focus == i, &t.name),
                            )
                            .on_hover_text(&t.name)
                            .clicked()
                        {
                            self.focus = i;
                        }
                    });
                }
            });
        ui.separator();
        let Some(part) = self.parts.get_mut(self.focus) else {
            return;
        };
        if !has_notes(&s.project.tracks[self.focus]) {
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
                            part.instrument = name.into();
                            part.clef = clef;
                            part.shift = shift;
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
                        ui.close();
                    }
                }
            });
        });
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
        ui.add(switch(&mut self.fingers, "Fingering hints", MINT));
        if self.fingers {
            ui.label(
                RichText::new("Piano chords · trumpet valves · string:semitones from open")
                    .size(12.)
                    .color(DIM),
            );
        }
    }
}
fn has_notes(t: &Track) -> bool {
    t.clips.iter().any(|c| !c.notes.is_empty())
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
            opt.focus = if self.project.tracks.get(self.track).is_some_and(has_notes) {
                self.track
            } else {
                self.project.tracks.iter().position(has_notes).unwrap_or(0)
            };
            if let Some((a, b)) = self.selected_range {
                opt.range(&self.project, a, b)
            }
        });
    }
    pub(super) fn score_window(&mut self, ctx: &Context) {
        let id = self.score_id();
        if self.capture_target("score") {
            self.open_score(ctx)
        }
        let Some(mut opt) = ctx.data(|d| d.get_temp::<Score>(id)).filter(|o| o.open) else {
            return;
        };
        opt.sync(&self.project);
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
                        && let Some(path) = dialog("MusicXML", "musicxml", &self.project.name)
                    {
                        self.export_score(path, opt.clone());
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
                        ui.centered_and_justified(|ui| {
                            label(ui, "Choose a MIDI track. Recordings need note data first.")
                        });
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
