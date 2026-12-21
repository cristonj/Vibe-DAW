//! Lower panel navigation and selected audio clip controls.

use super::*;

impl Studio {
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
                for (d, name) in [
                    (Dock::Editor, editor),
                    (Dock::Mixer, "Mixer"),
                    (Dock::Automation, "Automation"),
                    (Dock::Cues, "Notes & lyrics"),
                ] {
                    let active = !folded && self.dock == d;
                    let response = tab(ui, name, active);
                    if response.clicked() {
                        self.dock = d;
                        self.panes.collapsed = false;
                        ui.ctx().request_repaint();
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
                        toggle_sound(ui.ctx(), folded);
                        ui.ctx().request_repaint();
                    }
                    if self.dock == Dock::Cues
                        && ui
                            .ink_button("Prompter")
                            .on_hover_text("Teleprompter L")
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
                            "Duplicate",
                            shortcut!("Duplicate clip · ", "D"),
                            Color32::TRANSPARENT,
                            DIM,
                        )
                        .clicked()
                        {
                            self.duplicate()
                        }
                        ui.ink_menu_button("Clip", |ui| {
                            if let Some(j) = self.clip
                                && let Some(original) = self.selected()
                            {
                                let mut draft = original.clone();
                                let c = &mut draft;
                                field(ui, &mut c.name, 170., 60);
                                inspector(
                                    ui,
                                    "Start beat",
                                    &mut c.start,
                                    0.0..=MAX_BEATS - c.length,
                                    0.05,
                                );
                                let min =
                                    c.notes.iter().map(|n| n.start + 0.001).fold(0.01, f32::max);
                                inspector(
                                    ui,
                                    "Beats",
                                    &mut c.length,
                                    min..=MAX_BEATS - c.start,
                                    0.05,
                                );
                                ui.add(switch(&mut c.muted, "Mute clip", AMBER));
                                if *original != draft {
                                    if (original.start, original.length)
                                        == (draft.start, draft.length)
                                        || self.project.tracks[self.track].fits(
                                            draft.start,
                                            draft.length,
                                            Some(j),
                                        )
                                    {
                                        self.project.tracks[self.track].clips[j] = draft;
                                    } else {
                                        self.status =
                                            "Clips on one track need separate time ranges".into();
                                    }
                                }
                            }
                            if ui.ink_button("Delete clip").clicked() {
                                self.note = None;
                                self.delete_selection();
                                ui.close()
                            }
                        });
                    }
                    if let Some(t) = self.project.tracks.get(self.track) {
                        let mut title = t.name.chars().take(14).collect::<String>();
                        if t.name.chars().count() > 14 {
                            title.push('…')
                        }
                        ui.ink_menu_button(RichText::new(title).color(color(self.track)), |ui| {
                            let t = &mut self.project.tracks[self.track];
                            field(ui, &mut t.name, 165., 60);
                            if t.sound != Sound::Audio {
                                for sound in Sound::SYNTHS {
                                    if ui.ink_selectable(t.sound == sound, sound.name()).clicked() {
                                        t.sound = sound;
                                        ui.close()
                                    }
                                }
                                if ui.ink_button("Add clip in this bar").clicked() {
                                    let clip = pattern(&self.project.meter, self.beat);
                                    if !t.fits(clip.start, clip.length, None) {
                                        self.status = "Move the playhead to an empty bar".into();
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
                                let removed = self.track;
                                self.project.tracks.remove(removed);
                                self.project.remap(|k| {
                                    (k != removed).then(|| k - usize::from(k > removed))
                                });
                                self.select(self.track, None);
                                ui.close()
                            }
                        });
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

    fn audio_controls(&mut self, ui: &mut Ui) {
        self.take_lane(ui);
        let Some(original) = self.selected() else {
            return;
        };
        let mut draft = original.clone();
        let c = &mut draft;
        ui.horizontal(|ui| {
            ui.add(switch(&mut c.reverse, "Reverse", ACCENT));
            ui.add(switch(&mut c.repeat, "Loop sample", MINT));
        });
        ui.columns(2, |cols| {
            inspector(&mut cols[0], "Offset (s)", &mut c.offset, 0.0..=8192., 0.01);
            inspector(
                &mut cols[0],
                "Pitch (st)",
                &mut c.semitones,
                -36.0..=36.,
                0.1,
            );
            inspector(&mut cols[0], "Gain (dB)", &mut c.gain_db, -60.0..=12., 0.1);
            inspector(&mut cols[1], "Fade in (s)", &mut c.fade_in, 0.0..=60., 0.01);
            inspector(
                &mut cols[1],
                "Fade out (s)",
                &mut c.fade_out,
                0.0..=60.,
                0.01,
            );
        });
        if original != &draft {
            *self.selected_mut().unwrap() = draft;
        }
        label(
            ui,
            "Drag the clip to move it. Drag its right edge to trim or extend it.",
        );
    }
}
