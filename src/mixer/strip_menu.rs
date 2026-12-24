//! Handle channel strip menu actions and routing choices.

use super::*;
use crate::studio::typing::folder_field;
use eframe::egui;
#[derive(Clone, Copy, PartialEq)]
enum Route {
    Output,
    Send(usize),
    Duck,
}
impl Route {
    fn of(self, r: &mut crate::model::Routing) -> &mut Option<usize> {
        match self {
            Self::Output => &mut r.output,
            Self::Send(k) => &mut r.sends[k].0,
            Self::Duck => &mut r.duck,
        }
    }
}
/// "Bus 1", then the next number no track has.
fn next_bus(tracks: &[crate::model::Track]) -> String {
    let free = |name: &String| !tracks.iter().any(|t| t.name.eq_ignore_ascii_case(name));
    (1..).map(|n| format!("Bus {n}")).find(free).unwrap()
}

impl Studio {
    /// Choose where one of a channel's connections goes. Loops are not offered.
    fn route(&mut self, ui: &mut Ui, i: usize, route: Route) {
        let (label, none) = match route {
            Route::Output => ("Output", "Master"),
            Route::Send(k) => (Target::send(k).label(), "Off"),
            Route::Duck => ("Sidechain", "Off"),
        };
        let old = self.project.tracks[i].routing;
        let current = *route.of(&mut old.clone());
        let name = current.map_or(none, |j| self.project.tracks[j].name.as_str());
        egui::ComboBox::from_label(label)
            .truncate()
            .selected_text(name)
            .show_ui(ui, |ui| {
                let all = (0..self.project.tracks.len()).map(Some);
                for target in std::iter::once(None).chain(all) {
                    if target.is_some_and(|j| route != Route::Duck && !self.project.tracks[j].bus) {
                        continue;
                    }
                    let mut r = old;
                    *route.of(&mut r) = target;
                    self.project.tracks[i].routing = r;
                    let valid = self.project.order().is_some();
                    self.project.tracks[i].routing = old;
                    let text = target.map_or_else(
                        || none.to_string(),
                        |j| format!("{} {}", j + 1, self.project.tracks[j].name),
                    );
                    let choice = egui::Button::new(text)
                        .truncate()
                        .selected(current == target);
                    if ui
                        .add_enabled(valid, choice)
                        .on_disabled_hover_text("Would create feedback")
                        .clicked()
                    {
                        self.project.tracks[i].routing = r;
                        break;
                    }
                }
            });
    }

    pub(super) fn strip_menu(&mut self, hit: &Response, i: usize, master: bool) {
        crate::skin::context_menu(hit, |ui| {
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
                ui.ink_menu_button("Channel", |ui| {
                    tick(ui, &mut t.disabled, "Disabled");
                    ui.label("Folder");
                    folder_field(ui, vec![t.id.0], &t.folder);
                    let mut local = t.swing.is_some();
                    if tick(ui, &mut local, "Override swing").changed() {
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
                let mut bus = crate::model::Track::new(
                    &next_bus(&self.project.tracks),
                    crate::model::Sound::Audio,
                );
                bus.bus = true;
                bus.volume_db = 0.;
                self.project.tracks.push(bus);
            }
            if master {
                if menu_item(ui, "Reset volume to 0 dB", None) {
                    self.project.master_db = 0.;
                }
                ui.ink_menu_button("Fade out the ending", |ui| {
                    let last = self.project.meter.bar_before(self.project.beats());
                    for bars in [1, 2, 4, 8, 16].into_iter().filter(|&n| n <= last) {
                        let name = if bars == 1 {
                            "Last bar".into()
                        } else {
                            format!("Last {bars} bars")
                        };
                        if menu_item(ui, &name, None) {
                            self.arrange_edit(|p| crate::edit::fade_out(p, bars));
                        }
                    }
                });
                return;
            }
            let live = self.live();
            let mut lane = None;
            ui.ink_menu_button("Routing and sends", |ui| {
                let sends = self.project.tracks[i].routing.sends;
                // Show what is in use, at least two sends, and one free slot after them.
                let used = sends
                    .iter()
                    .rposition(|s| s.0.is_some())
                    .map_or(0, |k| k + 1);
                let shown = (used + 1).clamp(2, crate::model::SENDS);
                self.route(ui, i, Route::Output);
                for k in 0..shown {
                    self.route(ui, i, Route::Send(k));
                    let target = Target::send(k);
                    let auto = self.project.tracks[i].automation.read(target, live.beat);
                    let on = (Some(self.project.tracks[i].id.0), target);
                    let ink = track_color(&self.project.tracks[i], i);
                    let send = &mut self.project.tracks[i].routing.sends[k];
                    if send.0.is_some() {
                        let (rect, _) = ui.allocate_exact_size(vec2(90., 72.), Sense::hover());
                        let id = ui.id().with(("send", k));
                        let ask = live.run(on, &mut send.1, auto, |v, auto, link| {
                            knob(ui, rect, id, target.label(), v, ink, auto, link)
                        });
                        if let Some(ask) = ask {
                            lane = Some((target, ask));
                            ui.close();
                        }
                    }
                }
                self.route(ui, i, Route::Duck);
                let r = &mut self.project.tracks[i].routing;
                if r.duck.is_some() {
                    ui.add(egui::Slider::new(&mut r.amount, 0.0..=1.).text("Amount"));
                    ui.add(egui::Slider::new(&mut r.release, 0.01..=5.).text("Release (s)"));
                }
            });
            if let Some((target, ask)) = lane {
                self.asked(Some(i), target, ask);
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
            let initial = tint(t.strip_color.or(t.tint), color(i));
            if let Some(value) = crate::editor::context::colors::picker(ui, initial) {
                t.strip_color = value;
            }
        });
    }
}
