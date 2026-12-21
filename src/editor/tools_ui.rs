//! Shared controls for the piano toolbar and note context menu.

use super::*;
use crate::edit;
use note_menu::Command;
#[derive(Clone)]
pub(super) enum Operation {
    Quant(f32, f32, bool, f32),
    Scale(f32),
    Ramp(f32, f32),
    Compress(f32, f32),
    Length(f32, bool),
    Legato,
    Short,
    Transpose(i16, bool),
    Groove(String, f32),
    Extract((usize, usize), String, f32),
    Remove(String),
    Snap,
    Tool(Edit),
}
pub(super) fn preview(ctx: &Context) -> Option<Project> {
    if !ctx.input(|i| i.pointer.primary_down()) {
        ctx.data_mut(|d| d.remove::<Project>(Id::new("tool preview")));
        return None;
    }
    ctx.data(|d| d.get_temp(Id::new("tool preview")))
}
impl Studio {
    fn transformed(&self, op: Operation) -> anyhow::Result<Project> {
        use Operation::*;
        let mut p = self.project.clone();
        match op {
            Extract(id, name, g) => {
                anyhow::ensure!(!name.trim().is_empty(), "Name the groove");
                edit::extract_groove(&mut p, id, &name, g)?;
                return Ok(p);
            }
            Remove(name) => {
                p.grooves.retain(|g| g.name != name);
                return Ok(p);
            }
            _ => {}
        }
        let primary = (self.track, self.clip.unwrap());
        let ids: Vec<_> = if self.clips_selected.len() > 1 {
            self.clips_selected
                .iter()
                .copied()
                .filter(|&(i, j)| p.tracks[i].clips[j].sample.is_none())
                .collect()
        } else {
            vec![primary]
        };
        let mut left = Vec::new();
        let mut original_indices = Vec::new();
        if ids.len() == 1 && self.note.is_some() {
            let c = &mut p.tracks[primary.0].clips[primary.1];
            let mut take = vec![false; c.notes.len()];
            original_indices = self.note_indices();
            for &i in &original_indices {
                take[i] = true;
            }
            let mut i = 0;
            c.notes.retain(|n| {
                let keep = take[i];
                i += 1;
                if !keep {
                    left.push(*n);
                }
                keep
            });
        }
        match op {
            Quant(grid, v, false, 0.) => edit::piano_edit(
                &mut p,
                &ids,
                Edit::Quantize {
                    grid,
                    percent: (v * 100.).round() as u8,
                },
            )?,
            Quant(g, v, e, w) => edit::quantize(&mut p, &ids, g, v, e, w)?,
            Scale(v) => edit::velocity(&mut p, &ids, edit::Velocity::Scale(v))?,
            Ramp(a, b) => edit::velocity(&mut p, &ids, edit::Velocity::Ramp(a, b))?,
            Compress(threshold, ratio) => {
                edit::velocity(&mut p, &ids, edit::Velocity::Compress { threshold, ratio })?
            }
            Length(v, fixed) => edit::note_length(
                &mut p,
                &ids,
                if fixed {
                    edit::Length::Fixed(v)
                } else {
                    edit::Length::Scale(v)
                },
            )?,
            Legato => edit::note_length(&mut p, &ids, edit::Length::Legato)?,
            Short => edit::note_length(&mut p, &ids, edit::Length::Staccato)?,
            Transpose(n, d) => edit::transpose(&mut p, &ids, n, d)?,
            Groove(name, v) => edit::apply_groove(&mut p, &ids, &name, v)?,
            Tool(e) => edit::piano_edit(&mut p, &ids, e)?,
            Snap if p.keys.is_empty() => {
                let mask = tools::scale(p.key_at(0.))
                    .ok_or_else(|| anyhow::anyhow!("Set a major or minor key first"))?;
                edit::piano_edit(&mut p, &ids, Edit::Snap(mask))?
            }
            Snap => {
                for (i, j) in ids {
                    let c = &mut p.tracks[i].clips[j];
                    for n in &mut c.notes {
                        if let Some(mask) = tools::scale(self.project.key_at(c.start + n.start)) {
                            n.pitch = (0..128u8)
                                .filter(|k| mask[*k as usize % 12])
                                .min_by_key(|k| k.abs_diff(n.pitch))
                                .unwrap_or(n.pitch);
                        }
                    }
                }
                String::new()
            }
            _ => unreachable!(),
        };
        if !left.is_empty() {
            let c = &mut p.tracks[primary.0].clips[primary.1];
            if c.notes.len() == original_indices.len() {
                let mut notes = self.selected().unwrap().notes.clone();
                for (i, n) in original_indices.into_iter().zip(c.notes.iter()) {
                    notes[i] = *n;
                }
                c.notes = notes;
            } else {
                c.notes.extend(left);
            }
        }
        p.validate()?;
        Ok(p)
    }
    pub(super) fn advanced(&mut self, op: Operation) {
        let structural = matches!(
            op,
            Operation::Tool(Edit::Chop(_) | Edit::Glue | Edit::Arpeggiate { .. })
        );
        match self.transformed(op) {
            Ok(p) => {
                self.project = p;
                if structural {
                    self.note = None;
                    self.notes_selected.clear();
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }
}

use tools::{Direction, Edit, Taps};

const GHOST_NOTES_ID: &str = "roll-ghost-notes";

#[derive(Clone)]
struct Settings {
    strength: u8,
    timing: f32,
    velocity: f32,
    seed: u32,
    spacing: f32,
    direction: Direction,
    rate: f32,
    parts: u8,
    taps: Taps,
    grid: f32,
    ends: bool,
    swing: f32,
    scale: f32,
    a: f32,
    b: f32,
    ratio: f32,
    fixed: f32,
    degree: i16,
    name: String,
    groove: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            strength: 100,
            timing: 0.02,
            velocity: 0.08,
            seed: 1,
            spacing: 0.04,
            direction: Direction::Up,
            rate: 0.25,
            parts: 2,
            taps: Taps::default(),
            grid: 0.,
            ends: false,
            swing: 0.,
            scale: 1.,
            a: 0.4,
            b: 1.,
            ratio: 2.,
            fixed: 0.5,
            degree: 1,
            name: "Pocket".into(),
            groove: String::new(),
        }
    }
}

impl Studio {
    pub(super) fn piano_tools(&mut self, ui: &mut Ui) {
        let hit = ui.ink_button("Tools");
        if self.capture_target("tools") {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&hit));
        }
        Popup::menu(&hit)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let mut cmd = None;
                controls(ui, self, &mut cmd);
                if let Some(cmd) = cmd {
                    self.note_command(cmd, ui.ctx(), 0., 0, &mut None);
                }
            });
    }

    pub(super) fn apply_tool(&mut self, edit: Edit) {
        if self.clips_selected.len() > 1 {
            self.advanced(Operation::Tool(edit));
            return;
        }
        if let Some(clip) = self.selected() {
            let indices = self.note_indices();
            match tools::apply(clip, &indices, &self.project.meter, edit) {
                Ok(notes) if notes.as_slice() != clip.notes.as_slice() => {
                    self.selected_mut().unwrap().notes = notes.into();
                    self.notes_selected.clear();
                    self.note = None;
                }
                Err(message) => self.status = message.into(),
                _ => {}
            }
        }
    }
}

pub(super) fn submenu(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    let hit = ui.add(InkButton::new(name).right_text("\u{23f5}"));
    eframe::egui::containers::menu::SubMenu::new().show(ui, &hit, content);
}
pub(super) fn controls(ui: &mut Ui, studio: &Studio, out: &mut Option<Command>) {
    let id = Id::new("piano-tool-settings");
    let mut s = ui
        .data_mut(|d| d.get_temp::<Settings>(id))
        .unwrap_or_default();
    let mut action = None;
    if !studio.project.grooves.iter().any(|g| g.name == s.groove) {
        s.groove = studio
            .project
            .grooves
            .first()
            .map_or_else(String::new, |g| g.name.clone());
    }
    use Operation::*;
    if s.grid == 0. {
        s.grid = studio.snap;
    }
    macro_rules! live {
        ($ui:ident,$widget:expr,$op:expr) => {{
            let hit = $ui.add($widget);
            if hit.dragged()
                && let Ok(p) = studio.transformed($op)
            {
                $ui.data_mut(|d| d.insert_temp(Id::new("tool preview"), p));
            }
            if hit.drag_stopped() {
                *out = Some(Command::Advanced($op));
                $ui.close();
            }
        }};
    }
    macro_rules! run {
        ($ui:ident,$name:expr,$op:expr) => {
            if $ui.ink_button($name).clicked() {
                *out = Some(Command::Advanced($op));
                $ui.close();
            }
        };
    }

    let mut ghosts = ghost_notes(ui.ctx());
    if ui.checkbox(&mut ghosts, "Ghost notes").changed() {
        ui.data_mut(|d| d.insert_temp(Id::new(GHOST_NOTES_ID), ghosts));
    }
    if studio.clips_selected.len() > 1 {
        ui.label(format!("{} selected clips", studio.clips_selected.len()));
    } else if studio.note.is_some() {
        if ui.ink_button("Selection · Use whole clip").clicked() {
            *out = Some(Command::Clear);
        }
    } else {
        ui.label("Whole clip");
    }
    ui.separator();
    submenu(ui, "Quantize", |ui| {
        menu::snap_spacing(ui, &mut s.grid, None, false);
        ui.checkbox(&mut s.ends, "Quantize ends");
        live!(
            ui,
            Slider::new(&mut s.strength, 0..=100).text("Strength %"),
            Quant(s.grid, s.strength as f32 / 100., s.ends, s.swing)
        );
        live!(
            ui,
            Slider::new(&mut s.swing, 0.0..=1.).text("Swing"),
            Quant(s.grid, s.strength as f32 / 100., s.ends, s.swing)
        );
        run!(
            ui,
            "Apply to grid",
            Quant(s.grid, s.strength as f32 / 100., s.ends, s.swing)
        );
    });
    submenu(ui, "Groove", |ui| {
        menu::snap_spacing(ui, &mut s.grid, None, false);
        ui.add(input_box(TextEdit::singleline(&mut s.name), false));
        run!(
            ui,
            "Extract from this clip",
            Extract((studio.track, studio.clip.unwrap()), s.name.clone(), s.grid)
        );
        submenu(ui, "Extract from audio", |ui| {
            if !studio
                .project
                .tracks
                .iter()
                .any(|t| t.clips.iter().any(|c| c.sample.is_some()))
            {
                ui.label("Import an audio clip first");
            }
            ScrollArea::vertical().max_height(190.).show(ui, |ui| {
                for (i, t) in studio.project.tracks.iter().enumerate() {
                    for (j, c) in t
                        .clips
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.sample.is_some())
                    {
                        run!(
                            ui,
                            format!("{} / {}", t.name, c.name),
                            Extract((i, j), s.name.clone(), s.grid)
                        );
                    }
                }
            });
        });
        ScrollArea::vertical().max_height(140.).show(ui, |ui| {
            for g in &studio.project.grooves {
                ui.horizontal(|ui| {
                    ui.ink_selectable_value(&mut s.groove, g.name.clone(), &g.name);
                    run!(ui, "Remove", Remove(g.name.clone()));
                });
            }
        });
        if !s.groove.is_empty() {
            live!(
                ui,
                Slider::new(&mut s.strength, 0..=100).text("Strength %"),
                Groove(s.groove.clone(), s.strength as f32 / 100.)
            );
            run!(
                ui,
                "Apply groove",
                Groove(s.groove.clone(), s.strength as f32 / 100.)
            );
        }
    });
    submenu(ui, "Velocity", |ui| {
        live!(
            ui,
            Slider::new(&mut s.scale, 0.0..=2.).text("Scale"),
            Scale(s.scale)
        );
        run!(ui, "Scale", Scale(s.scale));
        live!(
            ui,
            Slider::new(&mut s.a, 0.0..=1.).text("Start"),
            Ramp(s.a, s.b)
        );
        live!(
            ui,
            Slider::new(&mut s.b, 0.0..=1.).text("End"),
            Ramp(s.a, s.b)
        );
        run!(ui, "Ramp", Ramp(s.a, s.b));
        live!(
            ui,
            Slider::new(&mut s.a, 0.0..=1.).text("Threshold"),
            Compress(s.a, s.ratio)
        );
        live!(
            ui,
            Slider::new(&mut s.ratio, 1.0..=12.).text("Ratio"),
            Compress(s.a, s.ratio)
        );
        run!(ui, "Compress", Compress(s.a, s.ratio));
    });
    submenu(ui, "Lengths", |ui| {
        live!(
            ui,
            Slider::new(&mut s.scale, 0.01..=4.).text("Scale"),
            Length(s.scale, false)
        );
        run!(ui, "Scale", Length(s.scale, false));
        live!(
            ui,
            Slider::new(&mut s.fixed, 0.03125..=4.).text("Beats"),
            Length(s.fixed, true)
        );
        run!(ui, "Fixed", Length(s.fixed, true));
        run!(ui, "Legato", Legato);
        run!(ui, "Staccato", Short);
    });
    submenu(ui, "Transpose", |ui| {
        for n in [-12, -1, 1, 12] {
            run!(
                ui,
                format!(
                    "{n:+} {}",
                    if n == 1 || n == -1 {
                        "semitone"
                    } else {
                        "semitones"
                    }
                ),
                Transpose(n, false)
            );
        }
        live!(
            ui,
            Slider::new(&mut s.degree, -14..=14).text("Scale degrees"),
            Transpose(s.degree, true)
        );
        run!(ui, "By degree", Transpose(s.degree, true));
    });
    submenu(ui, "Humanize", |ui| {
        live!(
            ui,
            Slider::new(&mut s.timing, 0.0..=0.25).text("Timing ± beats"),
            Tool(Edit::Humanize {
                beats: s.timing,
                velocity: s.velocity,
                seed: s.seed
            })
        );
        live!(
            ui,
            Slider::new(&mut s.velocity, 0.0..=1.).text("Velocity ±"),
            Tool(Edit::Humanize {
                beats: s.timing,
                velocity: s.velocity,
                seed: s.seed
            })
        );
        ui.add(DragValue::new(&mut s.seed).prefix("Seed "));
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Humanize {
                beats: s.timing,
                velocity: s.velocity,
                seed: s.seed,
            });
        }
    });
    submenu(ui, "Strum", |ui| {
        live!(
            ui,
            Slider::new(&mut s.spacing, -0.25..=0.25).text("Beats per note"),
            Tool(Edit::Strum { spacing: s.spacing })
        );
        ui.label("Negative starts at the top");
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Strum { spacing: s.spacing });
        }
    });
    submenu(ui, "Arpeggiate", |ui| {
        for (d, name) in [
            (Direction::Up, "Up"),
            (Direction::Down, "Down"),
            (Direction::UpDown, "Up-down"),
        ] {
            ui.ink_selectable_value(&mut s.direction, d, name);
        }
        live!(
            ui,
            Slider::new(&mut s.rate, 0.0625..=2.)
                .step_by(0.0625)
                .text("Beats per step"),
            Tool(Edit::Arpeggiate {
                direction: s.direction,
                rate: s.rate
            })
        );
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Arpeggiate {
                direction: s.direction,
                rate: s.rate,
            });
        }
    });
    submenu(ui, "Chop", |ui| {
        live!(
            ui,
            Slider::new(&mut s.parts, 2..=32).text("Steps"),
            Tool(Edit::Chop(s.parts))
        );
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Chop(s.parts));
        }
    });
    for (name, edit) in [
        ("Glue", Edit::Glue),
        ("Flip time", Edit::Reverse),
        ("Invert pitch", Edit::Invert),
    ] {
        if ui.ink_button(name).clicked() {
            action = Some(edit);
        }
    }
    if !studio.project.keys.is_empty() || tools::scale(&studio.project.key).is_some() {
        if ui.ink_button("Snap to project key").clicked() {
            *out = Some(Command::Advanced(Snap));
            ui.close();
        }
    } else {
        ui.label("Set a major or minor key to snap");
    }
    ui.separator();
    if ui
        .ink_button(format!("Tap tempo · {:.1} BPM", studio.project.bpm))
        .clicked()
        && let Some(bpm) = s.taps.tap(ui.input(|i| i.time))
    {
        *out = Some(Command::Tempo(bpm));
    }
    ui.data_mut(|d| d.insert_temp(id, s));
    if let Some(edit) = action {
        *out = Some(Command::Tool(edit));
        ui.close();
    }
}

pub(super) fn ghost_notes(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(Id::new(GHOST_NOTES_ID)).unwrap_or(false))
}

#[test]
fn preview_preserves_source_and_scopes_tools() {
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(Context::default()));
    let mut c = Clip::new("Part", 0., 4.);
    c.add(61, 0., 0.5, 0.8);
    c.add(61, 2., 0.5, 0.5);
    s.project.tracks[0].clips = vec![c.clone(), Clip::new("Second", 4., 4.)].into();
    s.project.tracks[0].clips[1].add(60, 0., 0.5, 1.);
    s.project.key = "C major".into();
    s.project.keys = vec![KeyChange {
        beat: 1.,
        key: "D major".into(),
    }]
    .into();
    s.select(0, Some(0));
    let snap = s.transformed(Operation::Snap).unwrap();
    assert_eq!(snap.tracks[0].clips[0].notes[0].pitch, 60);
    assert_eq!(snap.tracks[0].clips[0].notes[1].pitch, 61);
    s.note = Some(1);
    let preview = s.transformed(Operation::Scale(0.5)).unwrap();
    assert_eq!(s.selected().unwrap(), &c);
    assert_eq!(preview.tracks[0].clips[0].notes[1].velocity, 0.25);
    assert_eq!(preview.tracks[0].clips[0].notes[0].velocity, 0.8);
    s.clips_selected.extend([(0, 0), (0, 1)]);
    s.advanced(Operation::Transpose(12, false));
    assert_eq!(s.selected().unwrap().notes[0].pitch, 73);
    assert_eq!(s.project.tracks[0].clips[1].notes[0].pitch, 72);
}
