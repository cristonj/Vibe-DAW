//! Lower panel navigation and selected audio clip controls.

use super::*;
use crate::studio::shortcuts::Command;

impl Studio {
    pub(super) fn listen_buttons(&mut self, ui: &mut Ui) {
        for (looping, label) in [(false, "Listen"), (true, "Loop selection")] {
            let active = self.section.as_ref().is_some_and(|s| s.looping == looping);
            let glyph = if active {
                Icon::Stop
            } else if looping {
                Icon::Loop
            } else {
                Icon::Play
            };
            let key = InkButton::selectable(active, if active { "Stop" } else { label })
                .frame_when_inactive(true)
                .leading(glyph, if active { FG } else { MINT });
            if ui.add(key).on_hover_text("Hear selected clips in isolation while editing. The song loop stays unchanged.").clicked() {
                self.listen_selection(looping);
            }
        }
    }
    pub fn dock_ui(&mut self, ui: &mut Ui) {
        let sound = self.project.tracks.get(self.track).map(|t| t.sound);
        let folded = self.panes.collapsed;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                let editor = match sound {
                    Some(Sound::Drums) => "Step grid",
                    Some(Sound::Audio) => "Audio",
                    _ => "Piano roll",
                };
                let width = ui.available_width();
                let compact = width < 690.;
                if compact {
                    ui.spacing_mut().button_padding.x = 6.;
                    ui.spacing_mut().item_spacing.x = 4.;
                }
                let tabs = [
                    (Dock::Editor, editor),
                    (Dock::Rack, "Rack"),
                    (Dock::Mixer, "Mixer"),
                    (Dock::Automation, "Automation"),
                    (Dock::Cues, "Notes & lyrics"),
                ];
                let single = width < 610.;
                if single {
                    let current = tabs.iter().find(|(d, _)| *d == self.dock).unwrap().1;
                    let hit = ui.add(InkButton::new(current).dropdown());
                    Popup::menu(&hit).frame(glass_menu(ui)).show(|ui| {
                        for (d, name) in tabs {
                            if ui.ink_selectable(self.dock == d, name).clicked() {
                                self.dock = d;
                                self.panes.collapsed = false;
                                ui.close();
                            }
                        }
                    });
                } else {
                    for (d, name) in tabs {
                        let active = !folded && self.dock == d;
                        let response = tab(ui, name, active);
                        if active && response.double_clicked() {
                            self.panes.editor_full = !self.panes.editor_full;
                            ui.ctx().request_repaint();
                        } else if response.clicked() {
                            self.dock = d;
                            self.panes.collapsed = false;
                            ui.ctx().request_repaint();
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (glyph, hint) = if folded {
                        (Icon::Expand, "Expand editor")
                    } else {
                        (Icon::Collapse, "Collapse editor")
                    };
                    if tool(ui, glyph, hint).clicked() {
                        self.panes.collapsed = !folded;
                        self.panes.editor_full = false;
                        toggle_sound(ui.ctx(), folded);
                        ui.ctx().request_repaint();
                    }
                    if !folded && matches!(self.dock, Dock::Mixer | Dock::Automation) {
                        let on = self.controls.write;
                        let write = InkButton::selectable(on, "Write")
                            .frame_when_inactive(true)
                            .leading(Icon::Pen, if on { AMBER } else { DIM });
                        if ui
                            .add(write)
                            .on_hover_text(
                                "Write fader, knob and controller moves into automation while the song plays",
                            )
                            .clicked()
                        {
                            self.controls.write = !on;
                        }
                    }
                    if self.dock == Dock::Automation
                        && !folded
                        && ui.available_width() > zoom::ZOOM_WIDTH
                    {
                        self.timeline_zoom(ui, width - 6.);
                    }
                    if self.dock == Dock::Cues
                        && ui.available_width() > 177.
                        && ui
                            .add(InkButton::new("Sheet music"))
                            .clicked()
                    {
                        self.open_score(ui.ctx());
                    }
                    if self.dock == Dock::Cues
                        && ui
                            .add(InkButton::new("Prompter"))
                            .on_hover_text(Command::Teleprompter.tip("Teleprompter", &self.producer))
                            .clicked()
                    {
                        self.prompt.open = true;
                    }
                    if folded || self.dock == Dock::Cues {
                        return;
                    }
                    if self.dock == Dock::Editor && self.selected().is_some() {
                        if !matches!(sound, Some(Sound::Drums | Sound::Audio)) {
                            self.piano_tools(ui);
                        }
                        if control(
                            ui,
                            Icon::Copy,
                            if compact { "" } else { "Duplicate" },
                            &Command::Duplicate.tip("Duplicate clip", &self.producer),
                            RAISED,
                            FG,
                        )
                        .clicked()
                        {
                            self.picked = Picked::Clip;
                            self.duplicate()
                        }
                        ui.ink_menu_button("Clip", |ui| {
                            ui.horizontal(|ui| self.listen_buttons(ui));
                            if let Some(j) = self.clip
                                && let Some(original) = self.selected()
                            {
                                let mut draft = original.clone();
                                let c = &mut draft;
                                field(ui, &mut c.name, 170., 60).grouped("Clip name");
                                ui.horizontal(|ui| {
                                    ui.set_width(180.);
                                    label(ui, "Start");
                                    let right = Layout::right_to_left(Align::Center);
                                    ui.with_layout(right, |ui| {
                                        let range = 0.0..=MAX_BEATS - c.length;
                                        let meter = &self.project.meter;
                                        position_field(ui, &mut c.start, range, meter);
                                    });
                                }).response.grouped("Start");
                                let min =
                                    c.notes.iter().map(|n| n.start + 0.001).fold(0.01, f32::max);
                                inspector(
                                    ui,
                                    "Length",
                                    &mut c.length,
                                    min..=MAX_BEATS - c.start,
                                    0.05,
                                );
                                ui.add(switch(&mut c.muted, "Mute clip", AMBER));
                                if *original != draft {
                                    let ids: Vec<_> =
                                        self.clip_ids(self.track, j).into_iter().collect();
                                    let original = original.clone();
                                    let anchor = (self.track, j);
                                    if draft.start != original.start {
                                        super::arrangement::commands::move_selection(
                                            self,
                                            anchor,
                                            anchor.0,
                                            draft.start,
                                            false,
                                        );
                                    } else {
                                        self.arrange_edit(|p| {
                                            if draft.name != original.name {
                                                crate::edit::rename_clips(
                                                    p,
                                                    &ids,
                                                    true,
                                                    &draft.name,
                                                )
                                            } else if draft.muted != original.muted {
                                                crate::edit::mute_clips(p, &ids, true, draft.muted)
                                            } else {
                                                crate::edit::resize_clips(
                                                    p,
                                                    &ids,
                                                    true,
                                                    false,
                                                    draft.length - original.length,
                                                )
                                            }
                                        });
                                    }
                                }
                            }
                            if ui.ink_button("Delete clip").clicked() {
                                self.note = None;
                                self.tracks_selected.clear();
                                self.picked = Picked::Clip;
                                self.delete_selection();
                                ui.close()
                            }
                        });
                    }
                    if self.dock == Dock::Automation {
                        self.lane_owner(ui);
                    } else if let Some(t) = self.project.tracks.get(self.track) {
                        let mut title = t.name.chars().take(14).collect::<String>();
                        if t.name.chars().count() > 14 {
                            title.push('…')
                        }
                        let label_width = ui
                            .painter()
                            .layout_no_wrap(title.clone(), bold(13.), FG)
                            .size()
                            .x;
                        if label_width + 2. * ui.spacing().button_padding.x > ui.available_width() {
                            title = "Track".into();
                        }
                        ui.ink_menu_button(
                            RichText::new(title).color(track_ink(tint(t.tint, color(self.track)))),
                            |ui| {
                                let t = &mut self.project.tracks[self.track];
                                field(ui, &mut t.name, 165., 60);
                                if t.sound != Sound::Audio {
                                    for sound in Sound::SYNTHS {
                                        if ui
                                            .ink_selectable(t.sound == sound, sound.name())
                                            .clicked()
                                        {
                                            t.play(sound);
                                            ui.close()
                                        }
                                    }
                                    if ui.ink_button("Add clip in this bar").clicked() {
                                        let clip = pattern(&self.project.meter, self.beat);
                                        if !t.fits(clip.start, clip.length, None) {
                                            self.status =
                                                "Move the playhead to an empty bar".into();
                                            ui.close();
                                            return;
                                        }
                                        t.clips.push(clip);
                                        let n = t.clips.len() - 1;
                                        self.select(self.track, Some(n));
                                        self.dock = Dock::Editor;
                                        ui.close()
                                    }
                                }
                                if ui.ink_button("Remove track").clicked() {
                                    let ids = context::track_ids(self, self.track);
                                    self.delete_tracks(&ids);
                                    ui.close()
                                }
                            },
                        );
                    }
                });
            },
        );
        if folded || self.panes.collapsed {
            return;
        }
        ui.separator();
        match self.dock {
            Dock::Cues => self.cues(ui),
            Dock::Mixer => self.mixer(ui),
            Dock::Rack => self.rack_ui(ui),
            Dock::Automation => self.automation_ui(ui),
            Dock::Editor => match self.selected() {
                None => {
                    ui.centered_and_justified(|ui| {
                        label(ui, "Select a clip or double-click an empty bar to add one.")
                    });
                }
                Some(c) if c.sample.is_some() => {
                    ScrollArea::vertical().show(ui, |ui| self.audio_controls(ui));
                }
                _ => self.roll(ui, sound == Some(Sound::Drums)),
            },
        }
    }
}
