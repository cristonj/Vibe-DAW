//! Handle channel strip menu actions and routing choices.

use super::*;
use eframe::egui;
impl Studio {
    pub(super) fn strip_menu(&mut self, hit: &Response, i: usize, master: bool) {
        hit.context_menu(|ui| {
            let idx = (!master).then_some(i);
            if menu_item(ui, "Effects", None) {
                self.show_effects(idx);
            }
            if master && menu_item(ui, "Measure loudness", None) {
                self.measure();
            }
            if !master {
                let t = &mut self.project.tracks[i];
                if !t.bus
                    && menu_item(
                        ui,
                        if t.sound == crate::model::Sound::Audio {
                            "Slice clip to sampler"
                        } else {
                            "Instrument"
                        },
                        None,
                    )
                {
                    self.inserts.panel.instrument = Some(t.channel_id());
                    self.inserts.panel.source = usize::MAX;
                    self.inserts.panel.zone = 0;
                }
                ui.menu_button("Channel", |ui| {
                    ui.checkbox(&mut t.disabled, "Disabled");
                    ui.label("Folder");
                    ui.add(input_box(
                        TextEdit::singleline(&mut t.folder).char_limit(64),
                        false,
                    ));
                    let mut local = t.swing.is_some();
                    if ui.checkbox(&mut local, "Override swing").changed() {
                        t.swing = local.then_some(self.project.swing);
                    }
                    if let Some(x) = &mut t.swing {
                        ui.add(Slider::new(x, 0.0..=1.).text("Swing"));
                    }
                });
                if !t.bus
                    && menu_item(
                        ui,
                        if t.frozen.is_some() {
                            "Unfreeze"
                        } else {
                            "Freeze"
                        },
                        None,
                    )
                {
                    if t.frozen.is_some() {
                        self.status = crate::edit::unfreeze(&mut self.project, i)
                            .unwrap_or_else(|e| e.to_string());
                    } else {
                        self.render_channel(i, true);
                    }
                }
                if menu_item(ui, "Bounce to audio", None) {
                    self.render_channel(i, false);
                }
            }

            if self.project.tracks.len() < crate::model::MAX_TRACKS
                && menu_item(ui, "Add bus", None)
            {
                let mut bus = crate::model::Track::new("Bus", crate::model::Sound::Audio);
                bus.bus = true;
                bus.volume_db = 0.;
                self.project.tracks.push(bus);
            }
            if master {
                if menu_item(ui, "Reset volume to 0 dB", None) {
                    self.project.master_db = 0.;
                }
                return;
            }
            let beat = self.cursor_beat();
            let mut lane = None;
            ui.menu_button("Routing and sends", |ui| {
                for (slot, label) in ["Output", "Send A", "Send B", "Sidechain"]
                    .into_iter()
                    .enumerate()
                {
                    let old = self.project.tracks[i].routing;
                    let current = match slot {
                        0 => old.output,
                        3 => old.duck,
                        _ => old.sends[slot - 1].0,
                    };
                    let none = if slot == 0 { "Master" } else { "Off" };
                    let name = current.map_or(none, |j| self.project.tracks[j].name.as_str());
                    egui::ComboBox::from_label(label)
                        .truncate()
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for target in std::iter::once(None)
                                .chain((0..self.project.tracks.len()).map(Some))
                            {
                                if target.is_some_and(|j| slot != 3 && !self.project.tracks[j].bus)
                                {
                                    continue;
                                }
                                let mut r = old;
                                match slot {
                                    0 => r.output = target,
                                    3 => r.duck = target,
                                    _ => r.sends[slot - 1].0 = target,
                                }
                                self.project.tracks[i].routing = r;
                                let valid = self.project.order().is_some();
                                self.project.tracks[i].routing = old;
                                let text = target.map_or_else(
                                    || none.to_string(),
                                    |j| format!("{} {}", j + 1, self.project.tracks[j].name),
                                );
                                if ui
                                    .add_enabled(
                                        valid,
                                        egui::Button::new(text)
                                            .truncate()
                                            .selected(current == target),
                                    )
                                    .on_disabled_hover_text("Would create feedback")
                                    .clicked()
                                {
                                    self.project.tracks[i].routing = r;
                                    break;
                                }
                            }
                        });
                    let target = if slot == 1 {
                        Target::SendA
                    } else {
                        Target::SendB
                    };
                    let auto = self.project.tracks[i].automation.read(target, beat);
                    let r = &mut self.project.tracks[i].routing;
                    if current.is_some() {
                        match slot {
                            1 | 2 => {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(90., 72.), Sense::hover());
                                if knob(
                                    ui,
                                    rect,
                                    ui.id().with(slot),
                                    label,
                                    &mut r.sends[slot - 1].1,
                                    color(i),
                                    auto,
                                ) {
                                    lane = Some(target);
                                    ui.close();
                                }
                            }
                            3 => {
                                ui.add(egui::Slider::new(&mut r.amount, 0.0..=1.).text("Amount"));
                                ui.add(
                                    egui::Slider::new(&mut r.release, 0.01..=5.)
                                        .text("Release (s)"),
                                );
                            }
                            _ => {}
                        }
                    }
                }
            });
            if let Some(target) = lane {
                self.open_automation(i, target);
            }
            let t = &mut self.project.tracks[i];
            ui.label("Rename track");
            if ui
                .add(input_box(TextEdit::singleline(&mut t.name), false))
                .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter))
            {
                ui.close();
            }
            if menu_item(ui, "Reset volume to 0 dB", None) {
                t.volume_db = 0.;
            }
            if menu_item(ui, "Center pan", None) {
                t.pan = 0.;
            }
            if menu_item(ui, if t.mute { "Unmute" } else { "Mute" }, None) {
                t.mute ^= true;
            }
            if menu_item(ui, if t.solo { "Unsolo" } else { "Solo" }, None) {
                t.solo ^= true;
            }
            ui.separator();
            if menu_item(ui, "Add insert/effect…", None) {
                self.inserts.add_effect(t);
            }
            if menu_item(
                ui,
                "Clear inserts",
                t.inserts.is_empty().then_some("No inserts"),
            ) {
                t.inserts.clear();
            }
            ui.horizontal(|ui| {
                ui.label("Color");
                for j in 0..6 {
                    let c = color(j);
                    if ui
                        .add(InkButton::new(" ").fill(c).min_size(Vec2::splat(16.)))
                        .clicked()
                    {
                        t.strip_color = Some([c.r(), c.g(), c.b()]);
                        ui.close();
                    }
                }
            });
        });
    }
}
