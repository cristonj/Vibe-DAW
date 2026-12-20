//! Shared controls for the piano toolbar and note context menu.

use super::*;
use note_menu::Command;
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
        }
    }
}

impl Studio {
    pub(super) fn piano_tools(&mut self, ui: &mut Ui) {
        Popup::menu(&ui.ink_button("Tools"))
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

pub(super) fn controls(ui: &mut Ui, studio: &Studio, out: &mut Option<Command>) {
    let id = Id::new("piano-tool-settings");
    let mut s = ui
        .data_mut(|d| d.get_temp::<Settings>(id))
        .unwrap_or_default();
    let mut action = None;
    let mut ghosts = ghost_notes(ui.ctx());
    if ui.checkbox(&mut ghosts, "Ghost notes").changed() {
        ui.data_mut(|d| d.insert_temp(Id::new(GHOST_NOTES_ID), ghosts));
    }
    if studio.note.is_some() {
        if ui.ink_button("Selection · Use whole clip").clicked() {
            *out = Some(Command::Clear);
        }
    } else {
        ui.label("Whole clip");
    }
    ui.separator();
    ui.menu_button("Quantize", |ui| {
        ui.add(Slider::new(&mut s.strength, 0..=100).text("Strength %"));
        if ui.ink_button("Apply to grid").clicked() {
            action = Some(Edit::Quantize {
                grid: studio.snap,
                percent: s.strength,
            });
        }
    });
    ui.menu_button("Humanize", |ui| {
        ui.add(Slider::new(&mut s.timing, 0.0..=0.25).text("Timing ± beats"));
        ui.add(Slider::new(&mut s.velocity, 0.0..=1.).text("Velocity ±"));
        ui.add(DragValue::new(&mut s.seed).prefix("Seed "));
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Humanize {
                beats: s.timing,
                velocity: s.velocity,
                seed: s.seed,
            });
        }
    });
    ui.menu_button("Strum", |ui| {
        ui.add(Slider::new(&mut s.spacing, -0.25..=0.25).text("Beats per note"));
        ui.label("Negative starts at the top");
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Strum { spacing: s.spacing });
        }
    });
    ui.menu_button("Arpeggiate", |ui| {
        for (d, name) in [
            (Direction::Up, "Up"),
            (Direction::Down, "Down"),
            (Direction::UpDown, "Up-down"),
        ] {
            ui.ink_selectable_value(&mut s.direction, d, name);
        }
        ui.add(
            Slider::new(&mut s.rate, 0.0625..=2.)
                .step_by(0.0625)
                .text("Beats per step"),
        );
        if ui.ink_button("Apply").clicked() {
            action = Some(Edit::Arpeggiate {
                direction: s.direction,
                rate: s.rate,
            });
        }
    });
    ui.menu_button("Chop", |ui| {
        ui.add(Slider::new(&mut s.parts, 2..=32).text("Steps"));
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
    if let Some(mask) = tools::scale(&studio.project.key) {
        if ui
            .ink_button(format!("Snap to {}", studio.project.key))
            .clicked()
        {
            action = Some(Edit::Snap(mask));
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
