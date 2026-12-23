//! A plug-in's own window, its presets, and how it hears slides.
use super::*;
use std::time::Instant;

impl Inserts {
    /// The sound of the selected plug-in, above its controls.
    pub(super) fn sound(&mut self, ui: &mut Ui, t: &mut Track) {
        let channel = t.channel_id();
        let slot = &mut t.inserts[self.selection];
        let there = plugins::lookup(&slot.uid).is_some() && !slot.failed();
        ui.horizontal(|ui| {
            ui.set_min_height(28.);
            let open = self
                .windows
                .iter()
                .any(|w| (w.0, w.1) == (channel, slot.id.0));
            let hit = ui
                .add_enabled(there && !open, InkButton::new("Open window"))
                .on_hover_text("The plug-in’s own window")
                .on_disabled_hover_text(if open {
                    "Already open"
                } else {
                    "Plug-in unavailable"
                });
            if hit.clicked() {
                self.note = None;
                show(&mut self.windows, channel, slot, ui.ctx());
            }
            if ui
                .add_enabled(there, InkButton::new("Presets"))
                .on_hover_text("Choose a sound in the browser")
                .clicked()
            {
                self.presets = Some(slot.uid.clone());
            }
            if let Some(preset) = &slot.preset {
                let stored = plugins::stored(preset);
                let color = if stored { FG } else { AMBER };
                ui.scope(|ui| {
                    ui.set_max_width(150.);
                    ui.add(Label::new(RichText::new(&preset.name).color(color)).truncate())
                        .on_hover_text(if stored {
                            &preset.name
                        } else {
                            "This sound is not on this computer. Choose another preset, or remove it to hear the plug-in’s first sound."
                        });
                });
                if tool(ui, Icon::Close, "Remove preset").clicked() {
                    slot.start_from(None);
                    slot.mark_failed(false);
                }
            }
            if slot.instrument {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| bends(ui, slot));
            }
        });
    }
}

type Windows = Vec<(u64, u64, Editor)>;
fn show(windows: &mut Windows, channel: u64, slot: &Slot, ctx: &Context) {
    if windows.iter().all(|w| (w.0, w.1) != (channel, slot.id.0)) {
        let wake = ctx.clone();
        let editor = Editor::open(slot, move || wake.request_repaint());
        windows.push((channel, slot.id.0, editor));
    }
}

fn bends(ui: &mut Ui, slot: &mut Slot) {
    if let Bends::Wheel(range) = &mut slot.bends {
        ui.add(DragValue::new(range).range(1..=96).prefix("± "))
            .on_hover_text("Semitones. Set the same pitch bend range in the plug-in.");
    }
    let name = match slot.bends {
        Bends::Auto => "Slides: Auto",
        Bends::Wheel(_) => "Slides: Wheel",
        Bends::Mpe => "Slides: MPE",
    };
    let hit = ui
        .add(InkButton::new(name).dropdown())
        .on_hover_text("How the plug-in hears slides and bends");
    Popup::menu(&hit).show(|ui| {
        let wheel = match slot.bends {
            Bends::Wheel(n) => n,
            _ => 12,
        };
        for (bends, name, note) in [
            (
                Bends::Auto,
                "Automatic",
                "Each note on its own if the plug-in can, or else the pitch wheel, two semitones each way",
            ),
            (
                Bends::Wheel(wheel),
                "Pitch wheel",
                "For long slides on one note at a time. Set the same bend range in the plug-in.",
            ),
            (
                Bends::Mpe,
                "MPE",
                "Each note on its own. Switch on MPE in the plug-in too.",
            ),
        ] {
            let on = slot.bends == bends;
            if ui
                .add(InkButton::selectable(on, name).min_size(vec2(130., 24.)))
                .on_hover_text(note)
                .clicked()
            {
                slot.bends = bends;
                ui.close();
            }
        }
    });
}

impl Studio {
    /// Passes changes between open plug-in windows and the song.
    pub(super) fn plugin_windows(&mut self, ctx: &Context) {
        let rack = &mut self.inserts;
        if rack.windows.is_empty() {
            return;
        }
        let mut said = None;
        let mut moved = false;
        let tracks = &mut self.project.tracks;
        rack.windows.retain_mut(|(channel, id, editor)| {
            let found = tracks.iter().enumerate().find_map(|(i, t)| {
                let slot = t.inserts.iter().position(|s| s.id.0 == *id)?;
                (t.channel_id() == *channel).then_some((i, slot))
            });
            // Its plug-in left the song.
            let Some((i, j)) = found else { return false };
            let mut slot = tracks[i].inserts[j].clone();
            let mut open = true;
            for change in editor.sync(&mut slot) {
                match change {
                    Change::Values(_) | Change::Preset(_) => moved = true,
                    Change::Failed(e) => said = Some(e),
                    Change::Closed => open = false,
                }
            }
            if slot != tracks[i].inserts[j] {
                tracks[i].inserts[j] = slot;
            }
            open
        });
        if moved {
            // One gesture is one step to undo.
            self.controls.moved = Some(Instant::now());
        }
        if let Some(e) = said {
            self.status.clone_from(&e);
            rack.note = Some(e);
        }
        if cfg!(target_os = "macos") {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    /// Gives a sound to its plug-in on a track, adding the plug-in if needed.
    pub(in crate::studio) fn use_preset(
        &mut self,
        track: usize,
        uid: &str,
        preset: plugins::Preset,
    ) -> Result<()> {
        let i = self.slot_for(track, uid)?;
        let t = &mut self.project.tracks[track];
        self.status = format!("{} on {}", preset.name, t.name);
        t.inserts[i].start_from(Some(preset));
        t.inserts[i].mark_failed(false);
        Ok(())
    }
    /// Opens a plug-in's own window for the selected track.
    pub(in crate::studio) fn show_window(&mut self, ctx: &Context, uid: &str) -> Result<()> {
        let i = self.slot_for(self.track, uid)?;
        let t = &self.project.tracks[self.track];
        show(
            &mut self.inserts.windows,
            t.channel_id(),
            &t.inserts[i],
            ctx,
        );
        Ok(())
    }
    /// Where a plug-in is on a track. It is added if it is not there yet.
    fn slot_for(&mut self, track: usize, uid: &str) -> Result<usize> {
        let rack = &self.inserts;
        let t = self
            .project
            .tracks
            .get(track)
            .ok_or_else(|| anyhow::anyhow!("Select a track first"))?;
        let ours = |i: usize| t.inserts.get(i).is_some_and(|s| s.uid == uid);
        let known = Some(rack.selection)
            .filter(|&i| rack.channel == Some(t.channel_id()) && ours(i))
            .or_else(|| (0..t.inserts.len()).find(|&i| ours(i)));
        match known {
            Some(i) => Ok(i),
            None => {
                self.insert_on(track, uid)?;
                Ok(self.inserts.selection)
            }
        }
    }
}
