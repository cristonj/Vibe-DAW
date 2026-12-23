//! Copy and paste for clips and notes, from the keyboard and from menus.

use super::*;
use crate::{
    edit::ClipId,
    files::{MAX_FRAMES, Sample},
};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::text_selection::LabelSelectionState;
use std::{collections::BTreeSet, sync::Arc};

/// What was copied last. It outlives the project it came from.
#[derive(Clone)]
pub(super) enum Clipboard {
    Clips(Vec<CopiedClip>),
    Notes(Vec<Note>),
}
/// A clip, how far below the topmost one it sat, and the recordings it plays.
#[derive(Clone)]
pub(super) struct CopiedClip {
    row: usize,
    clip: Clip,
    samples: Vec<Arc<Sample>>,
}

impl Clipboard {
    pub(super) fn read(ctx: &Context) -> Option<Self> {
        ctx.data(|d| d.get_temp(Id::new("song clipboard")))
    }
    /// Ctrl+V only arrives when the system clipboard holds text, and that text
    /// also shows whether something else was copied since.
    fn store(self, ctx: &Context) -> String {
        let what = self.what();
        ctx.copy_text(self.marker());
        ctx.data_mut(|d| d.insert_temp(Id::new("song clipboard"), self));
        what
    }
    fn what(&self) -> String {
        let (n, name) = match self {
            Self::Clips(v) => (v.len(), "clip"),
            Self::Notes(v) => (v.len(), "note"),
        };
        format!("{n} {name}{}", if n == 1 { "" } else { "s" })
    }
    fn marker(&self) -> String {
        format!("Vibe · {}", self.what())
    }
}

/// Whether copied clips fit with the topmost on `track`, starting at `at`.
pub(super) fn room(p: &Project, clips: &[CopiedClip], track: usize, at: f32) -> Result<()> {
    for CopiedClip { row, clip, .. } in clips {
        let t = p
            .tracks
            .get(track + row)
            .context("Not enough tracks below for these clips")?;
        ensure!(!t.bus, "{} is a bus and holds no clips", t.name);
        ensure!(
            clip.sample.is_some() == (t.sound == Sound::Audio),
            if clip.sample.is_some() {
                "Audio clips need an audio track"
            } else {
                "MIDI clips need an instrument track"
            }
        );
        let (start, end) = (at + clip.start, at + clip.end());
        ensure!(end <= MAX_BEATS, "The clips do not fit before the end");
        if let Some(c) = t.clips.iter().find(|c| c.end() > start && c.start < end) {
            let bar = p.meter.bar_at(c.start.max(start));
            anyhow::bail!("{} already has a clip at bar {bar}", t.name);
        }
    }
    Ok(())
}

impl Studio {
    pub(super) fn copy_clips(&mut self, ctx: &Context, ids: &[ClipId]) {
        let clip = |&(i, j): &ClipId| &self.project.tracks[i].clips[j];
        let Some(top) = ids.iter().map(|k| k.0).min() else {
            return;
        };
        let left = ids.iter().map(|k| clip(k).start).fold(f32::MAX, f32::min);
        let copied = ids.iter().map(|k| {
            let mut c = clip(k).clone();
            c.start -= left;
            let used = c.sample.into_iter().chain(c.takes.iter().map(|t| t.sample));
            let samples = used.map(|n| self.project.samples[n].clone()).collect();
            CopiedClip {
                row: k.0 - top,
                clip: c,
                samples,
            }
        });
        let what = Clipboard::Clips(copied.collect()).store(ctx);
        self.status = format!("Copied {what}");
    }

    pub(super) fn copy_notes(&mut self, ctx: &Context) {
        let ids = self.note_indices();
        let Some(c) = self.selected() else { return };
        let notes: Vec<_> = ids.iter().map(|&i| c.notes[i]).collect();
        if !notes.is_empty() {
            let what = Clipboard::Notes(notes).store(ctx);
            self.status = format!("Copied {what}");
        }
    }

    pub(super) fn paste_clips(&mut self, clips: Vec<CopiedClip>, track: usize, at: f32) {
        let mut ids = BTreeSet::new();
        let pasted = self.arrange_edit(|p| {
            room(p, &clips, track, at)?;
            let count = clips.len();
            for CopiedClip { row, clip, samples } in clips {
                let mut c = clip;
                c.start += at;
                c.id = crate::model::ObjectId::new();
                let used = c
                    .sample
                    .iter_mut()
                    .chain(c.takes.iter_mut().map(|t| &mut t.sample));
                for (index, sample) in used.zip(samples) {
                    let held = p.samples.iter().position(|x| Arc::ptr_eq(x, &sample));
                    *index = held.unwrap_or_else(|| {
                        p.samples.push(sample);
                        p.samples.len() - 1
                    });
                }
                let t = &mut p.tracks[track + row];
                ids.insert((track + row, t.clips.len()));
                t.clips.push(c);
            }
            let frames: usize = p.samples.iter().map(|s| s.frames.len()).sum();
            ensure!(frames <= MAX_FRAMES, "Project audio limit reached");
            p.validate()?;
            Ok(format!(
                "Pasted {count} clip{} at bar {}",
                if count == 1 { "" } else { "s" },
                p.meter.bar_at(at)
            ))
        });
        if pasted {
            self.set_clips(ids, None);
            self.panes.collapsed = false;
        }
    }

    /// Where pasted notes go: the playhead when it is inside the open clip,
    /// otherwise straight after the selection.
    pub(super) fn paste_beat(&self) -> f32 {
        let Some(c) = self.selected() else { return 0. };
        if (c.start..c.end()).contains(&self.beat) {
            return self.beat - c.start;
        }
        let ends = self.note_indices().into_iter().map(|i| {
            let n = &c.notes[i];
            n.start + n.duration
        });
        ends.fold(0., f32::max)
    }

    pub(super) fn paste_notes(&mut self, notes: &[Note], at: f32) {
        let Some(j) = self.clip.filter(|_| self.selected().is_some()) else {
            self.status = "Open a clip to paste notes into".into();
            return;
        };
        let i = self.track;
        let first = self.project.tracks[i].clips[j].notes.len();
        let pasted = self.arrange_edit(|p| {
            let c = &mut p.tracks[i].clips[j];
            ensure!(c.sample.is_none(), "Notes need a MIDI clip");
            let left = notes.iter().map(|n| n.start).fold(f32::MAX, f32::min);
            let end = notes
                .iter()
                .map(|n| n.start + n.duration)
                .fold(0., f32::max);
            ensure!(
                at >= 0. && at + end - left <= c.length + 0.00001,
                "Notes do not fit in this clip"
            );
            c.notes.extend(notes.iter().map(|n| Note {
                start: n.start - left + at,
                ..*n
            }));
            p.validate()?;
            Ok(format!(
                "Pasted {} note{}",
                notes.len(),
                if notes.len() == 1 { "" } else { "s" }
            ))
        });
        if pasted {
            self.notes_selected = (first..first + notes.len()).collect();
            self.note = Some(first);
        }
    }

    /// Copy, Cut and Paste arrive as their own events, not as keys.
    pub(crate) fn clipboard_keys(&mut self, ctx: &Context) -> bool {
        if self.dock != Dock::Editor || LabelSelectionState::load(ctx).has_selection() {
            return false;
        }
        let event = ctx.input(|i| {
            let mut events = i.events.iter();
            events
                .find(|e| matches!(e, Event::Copy | Event::Cut | Event::Paste(_)))
                .cloned()
        });
        let Some(event) = event else { return false };
        if let Event::Paste(text) = event {
            match Clipboard::read(ctx).filter(|c| c.marker() == text.trim()) {
                Some(Clipboard::Clips(clips)) => self.paste_clips(clips, self.track, self.beat),
                Some(Clipboard::Notes(notes)) => self.paste_notes(&notes, self.paste_beat()),
                None => return false,
            }
            return true;
        }
        match self.edit_target() {
            EditTarget::Notes => self.copy_notes(ctx),
            EditTarget::Clips(ids) => self.copy_clips(ctx, &ids),
            _ => return false,
        }
        if event == Event::Cut {
            self.delete_selection();
            self.status = self.status.replacen("Copied", "Cut", 1);
        }
        true
    }
}
