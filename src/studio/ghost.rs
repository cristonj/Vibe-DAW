//! Suggest what comes next in the clip, tracks or lyric being edited. A preview
//! starts after an edit or on request, never from playback or navigation.

use super::*;
use crate::suggest::{self, Suggestion};
use shortcuts::Command;
use std::{cell::Cell, sync::mpsc, time::Duration};

/// Held with Right to take part of a suggestion. A Mac switches desktops with Control.
pub(super) const PART: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::COMMAND
} else {
    Modifiers::CTRL
};

mod apply;
mod listen;
mod paint;
#[cfg(test)]
mod tests;

const LYRIC_DELAY_SECONDS: f64 = 0.12;
const EDIT_DELAY_SECONDS: f64 = 0.02;
/// Accepting everything offers the next bars until a clip is this long.
const CHAIN_BARS: u32 = 16;

#[derive(Clone, Copy, PartialEq)]
enum Anchor {
    Roll {
        beat: f32,
        edited: Option<u8>,
        drums: bool,
    },
    Lyric(usize, Id),
    /// `scope` holds one bit per track being arranged. None means the song.
    Arrange {
        beat: f32,
        until: Option<f32>,
        scope: Option<u64>,
    },
}

impl Anchor {
    /// Index into the per-editor switches in Settings.
    fn surface(self) -> usize {
        match self {
            Self::Roll { drums: true, .. } => 0,
            Self::Roll { .. } => 1,
            Self::Lyric(..) => 2,
            Self::Arrange { .. } => 3,
        }
    }

    fn predict(self, p: &Project, s: Selection) -> Vec<Suggestion> {
        let candidates = match self {
            Self::Roll { beat, edited, .. } => s
                .clip
                .map_or_else(Vec::new, |c| suggest::notes(p, s.track, c, beat, edited)),
            Self::Lyric(i, _) => suggest::lyric(p, i),
            Self::Arrange { beat, until, scope } => suggest::sections(p, beat, until, scope),
        };
        let mut out: Vec<Suggestion> = Vec::new();
        for candidate in candidates {
            if let Some(first) = candidate.text.first()
                && let Some(prev) = out
                    .iter_mut()
                    .find(|existing| existing.text.first() == Some(first))
            {
                if candidate.text.len() + candidate.cues.len() > prev.text.len() + prev.cues.len() {
                    *prev = candidate;
                }
                continue;
            }
            out.push(candidate);
        }
        out
    }
}

struct Preview {
    anchor: Anchor,
    project: Project,
    selection: Selection,
    /// The song tab this suggestion belongs to. Survives dock/track switches so
    /// the musician can preview across screens before accepting or ignoring.
    workspace: u64,
    due: f64,
    worker: Option<mpsc::Receiver<Vec<Suggestion>>>,
    ideas: Vec<Suggestion>,
    index: usize,
    asked: bool,
    announced: bool,
}

impl Preview {
    fn current(&self) -> Option<&Suggestion> {
        self.ideas.get(self.index)
    }

    fn current_mut(&mut self) -> Option<&mut Suggestion> {
        self.ideas.get_mut(self.index)
    }
}

#[derive(Default)]
pub(crate) struct Ghost {
    trigger: Option<Anchor>,
    asked: bool,
    preview: Option<Preview>,
    visible: Cell<bool>,
    spot: Cell<Option<paint::Spot>>,
    pill: Option<Rect>,
    lyric_card: Cell<Option<Rect>>,
    /// The lyric field holding the caret in this frame.
    field: Cell<Option<paint::Field>>,
    caret: bool,
    /// Scroll to the suggested section when it was asked for.
    reveal: bool,
    /// Put the caret in the lyric for a screenshot.
    focus: bool,
    accepted: u8,
    /// Prior transport position while playing a disposable suggestion mix.
    pub(super) listen_origin: Option<f32>,
}

impl Ghost {
    pub(super) fn invalidate(&mut self) {
        self.trigger = None;
        self.asked = false;
        self.preview = None;
        self.pill = None;
        self.reveal = false;
        self.visible.set(false);
    }

    /// An edit in the open clip. `edited` is the pitch that was written.
    pub(crate) fn roll(&mut self, beat: f32, edited: Option<u8>, drums: bool) {
        self.trigger = Some(Anchor::Roll {
            beat,
            edited,
            drums,
        })
    }

    /// Clips were placed on these tracks and end at `beat`.
    pub(crate) fn arrange(&mut self, beat: f32, tracks: impl IntoIterator<Item = usize>) {
        let scope = tracks
            .into_iter()
            .filter(|i| *i < 64)
            .fold(0, |bits, i| bits | 1 << i);
        self.trigger = Some(Anchor::Arrange {
            beat,
            until: None,
            scope: Some(scope),
        })
    }

    /// egui surrenders the field's focus when constructing its response to a
    /// click elsewhere. Restore it afterwards for clicks on its own preview.
    pub(crate) fn retain_lyric_focus(&self, field: &Response) -> bool {
        if let Some(Anchor::Lyric(_, id)) = self.preview.as_ref().map(|v| v.anchor)
            && id == field.id
            && field
                .ctx
                .input(|i| i.pointer.any_down() || i.pointer.any_released())
        {
            field.request_focus();
            return true;
        }
        false
    }

    /// Only a screenshot holds the caret in the lyric.
    pub(crate) fn holds_caret(&self) -> bool {
        self.focus
    }

    fn idea(&self) -> Option<&Suggestion> {
        let v = self.preview.as_ref()?;
        v.current()
    }

    fn count(&self) -> (usize, usize) {
        let Some(v) = self.preview.as_ref() else {
            return (0, 0);
        };
        (v.index, v.ideas.len())
    }
}

impl Studio {
    fn ghost_valid(&self, ctx: &Context, a: Anchor) -> bool {
        if !self.producer.studio_prefs().autocomplete[a.surface()]
            || self.settings_open
            || self.projects.open
            || self.pending.is_some()
            || self.error.is_some()
            || self.recording.open
            || (self.capture.is_none() && !ctx.input(|i| i.focused))
        {
            return false;
        }
        let focus = ctx.memory(|m| m.focused());
        match a {
            Anchor::Lyric(i, id) => {
                self.dock == Dock::Cues
                    && self.selected_cue == i
                    && (self.capture.is_some() || self.ghost.caret && focus == Some(id))
            }
            Anchor::Roll { .. } | Anchor::Arrange { .. } => focus.is_none(),
        }
    }

    pub(super) fn cycle_idea(&mut self, delta: isize) {
        let listening = self.ghost.listen_origin.is_some();
        if listening {
            self.stop_idea();
        }
        let Some(v) = self.ghost.preview.as_mut() else {
            return;
        };
        if v.ideas.len() <= 1 {
            return;
        }
        let len = v.ideas.len() as isize;
        v.index = (v.index as isize + delta).rem_euclid(len) as usize;
        v.announced = false;
        if listening {
            self.toggle_idea();
        }
    }

    pub(super) fn ghost_keys(&mut self, ctx: &Context) {
        let visible = self.ghost.visible.replace(false);
        let Some(v) = &self.ghost.preview else { return };
        let lyric = matches!(v.anchor, Anchor::Lyric(..));
        let card = self.ghost.lyric_card.take();
        let on_control = |p: Pos2| {
            self.ghost.pill.is_some_and(|r| r.contains(p)) || card.is_some_and(|r| r.contains(p))
        };
        let typed = ctx.input(|i| {
            i.events.iter().any(|e| match e {
                Event::PointerButton {
                    pos, pressed: true, ..
                } if lyric => !on_control(*pos),
                Event::Ime(_) | Event::Text(_) => true,
                _ => false,
            })
        });
        if typed
            || !self.ghost_valid(ctx, v.anchor)
            || v.workspace != self.workspace.id
            || v.project != self.project
        {
            self.stop_idea();
            self.ghost.preview = None;
            return;
        }
        let has_idea = v.current().is_some();
        if !visible && !has_idea {
            self.ghost.caret = false;
            return;
        }
        self.ghost.caret = false;
        let plain = ctx.input(|i| !i.modifiers.any());
        let press = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if plain && press(Modifiers::NONE, Key::Escape) {
            self.stop_idea();
            self.ghost.preview = None;
        } else if self.pressed(ctx, Command::IdeaListen) {
            self.toggle_idea();
        } else if self.pressed(ctx, Command::IdeaOn) {
            self.cycle_idea(1);
        } else if self.pressed(ctx, Command::IdeaBack) {
            self.cycle_idea(-1);
        } else if plain && press(Modifiers::NONE, Key::Tab) {
            self.ghost_accept(ctx, false);
        } else if press(PART, Key::ArrowRight) {
            self.ghost_accept(ctx, true);
        }
    }

    fn ghost_accept(&mut self, ctx: &Context, partial: bool) {
        self.stop_idea();
        let Some(mut v) = self.ghost.preview.take() else {
            return;
        };
        if self.project != v.project {
            return;
        }
        let Some(mut idea) = v.current_mut().map(std::mem::take) else {
            return;
        };
        let before = self.project.clone();
        let mut next = before.clone();
        let rest = apply::accept(&mut next, &mut idea, partial);
        if next.validate().is_err() || next == before {
            return;
        }
        self.history.finish();
        self.project = next;
        self.glow.follow(&before, &self.project);
        self.ghost.accepted = self.ghost.accepted.saturating_add(1);
        if rest {
            v.project = self.project.clone();
            v.ideas = vec![idea];
            v.index = 0;
            self.ghost.preview = Some(v);
        } else if let Anchor::Roll { drums, .. } = v.anchor
            && let Some(c) = self.selected()
        {
            let bars = self.project.meter.bars_between(c.start, c.end());
            if bars < CHAIN_BARS as f32 {
                self.ghost.roll(c.length, None, drums);
            }
        }
        ctx.request_repaint();
    }

    /// Ask for a suggestion where the musician is working right now.
    pub(super) fn suggest_now(&mut self, ctx: &Context) {
        self.ghost.invalidate();
        let anchor = self.working_place(ctx);
        if let Some(a) = anchor
            && !self.producer.studio_prefs().autocomplete[a.surface()]
        {
            self.status = "Turn on suggestions in Settings, Editing".into();
            return;
        }
        self.ghost.trigger = anchor;
        self.ghost.asked = anchor.is_some();
        ctx.request_repaint();
    }

    fn working_place(&self, ctx: &Context) -> Option<Anchor> {
        let song = self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .fold(0., f32::max);
        if self.dock == Dock::Cues
            && self
                .project
                .cues
                .get(self.selected_cue)
                .is_some_and(|c| c.lyric)
            && let Some(id) = ctx.data(|d| d.get_temp::<Id>(Id::new("song text focus")))
            && ctx.memory(|m| m.has_focus(id))
        {
            return Some(Anchor::Lyric(self.selected_cue, id));
        }
        // A bar range drawn on the ruler is the most explicit place there is.
        if let Some((beat, end)) = self.selected_range {
            return Some(Anchor::Arrange {
                beat,
                until: Some(end),
                scope: None,
            });
        }
        if self.clips_selected.len() > 1 {
            let clips = self
                .clips_selected
                .iter()
                .filter_map(|&(i, j)| self.project.tracks.get(i)?.clips.get(j));
            return Some(Anchor::Arrange {
                beat: clips.map(Clip::end).fold(0., f32::max),
                until: None,
                scope: Some(self.clips_selected.iter().fold(0, |b, (i, _)| b | 1 << i)),
            });
        }
        if self.dock == Dock::Editor
            && !self.panes.collapsed
            && let Some(c) = self.selected().filter(|c| c.sample.is_none())
            && (self.beat < song || song == 0.)
        {
            let drums = self.project.tracks[self.track].sound == Sound::Drums;
            if let Some(n) = self.note.and_then(|i| c.notes.get(i)) {
                return Some(Anchor::Roll {
                    beat: n.start,
                    edited: Some(n.pitch),
                    drums,
                });
            }
            // Resume after the last written bar, or later at the playhead.
            let meter = &self.project.meter;
            let last = c.notes.iter().map(|n| n.start).reduce(f32::max);
            let written = last.map_or(0., |b| {
                (meter.bar_end(meter.bar_at(c.start + b)) - c.start).min(c.length)
            });
            let head = self.beat - c.start;
            let beat = if head > written && head < c.length {
                meter.bar_start(meter.bar_at(self.beat)).max(c.start) - c.start
            } else {
                written
            };
            return Some(Anchor::Roll {
                beat,
                edited: None,
                drums,
            });
        }
        let taken = self.project.tracks.iter().any(|t| {
            t.clips
                .iter()
                .any(|c| c.start <= self.beat && c.end() > self.beat)
        });
        Some(Anchor::Arrange {
            beat: if taken { song } else { self.beat },
            until: None,
            scope: None,
        })
    }

    /// Hidden capture windows never receive an edit. Resolve the real prediction
    /// at once so a screenshot cannot race the worker.
    pub(super) fn capture_suggestion(&mut self, beat: f32, accept: usize) {
        let drums = self.project.tracks[self.track].sound == Sound::Drums;
        let anchor = Anchor::Roll {
            beat,
            edited: None,
            drums,
        };
        self.capture_ghost(anchor, accept);
    }

    pub(super) fn capture_section(&mut self, beat: f32) {
        self.capture_ghost(
            Anchor::Arrange {
                beat,
                until: None,
                scope: None,
            },
            0,
        );
    }

    pub(super) fn capture_lyric(&mut self, index: usize) {
        self.ghost.focus = true;
        self.capture_ghost(Anchor::Lyric(index, Id::NULL), 0);
    }

    fn capture_ghost(&mut self, anchor: Anchor, accept: usize) {
        let selection = self.selection();
        let mut ideas = anchor.predict(&self.project, selection);
        let Some(mut idea) = (!ideas.is_empty()).then(|| ideas.remove(0)) else {
            return;
        };
        for _ in 0..accept {
            if !apply::accept(&mut self.project, &mut idea, true) {
                return;
            }
        }
        ideas.insert(0, idea);
        self.ghost.preview = Some(Preview {
            anchor,
            selection,
            project: self.project.clone(),
            workspace: self.workspace.id,
            due: 0.,
            worker: None,
            ideas,
            index: 0,
            asked: false,
            announced: true,
        });
    }

    /// The top note of a clip together with what is suggested for it.
    pub(super) fn capture_top(&self, clip: &Clip) -> Option<u8> {
        let added = self.ghost.idea().and_then(|s| s.notes.as_ref());
        let added = added.into_iter().flat_map(|n| &n.notes);
        clip.notes.iter().chain(added).map(|n| n.pitch).max()
    }

    /// Schedule a preview after input settles and poll its worker without
    /// blocking the interface. Audio never waits for it.
    pub(super) fn ghost_update(&mut self, ctx: &Context, changed: bool) {
        if changed || self.ghost.trigger.is_some() {
            self.stop_idea();
        }
        self.ghost_schedule(ctx, changed);
        if self.ghost.preview.is_none() || !self.ghost.visible.get() {
            self.stop_idea();
            self.ghost.pill = None;
            self.ghost.spot.set(None);
            return;
        }
        match self.ghost.control(ctx, &self.project, &self.producer) {
            Some(paint::Press::Accept) => {
                // Outside the frame's own before and after comparison.
                let (before, focus) = (self.project.clone(), self.editor_selection());
                self.ghost_accept(ctx, false);
                if self.project != before {
                    crate::edit::sync_links(&before, &mut self.project);
                    self.history.versions.edit(&before, &self.project, None);
                    self.history.record(before, focus, false);
                    self.changed();
                }
            }
            Some(paint::Press::Listen) => self.toggle_idea(),
            Some(paint::Press::Prev) => self.cycle_idea(-1),
            Some(paint::Press::Next) => self.cycle_idea(1),
            Some(paint::Press::Track(track)) if track < self.project.tracks.len() => {
                self.track = track;
                self.clip = self.project.tracks[track].clips.len().checked_sub(1);
                self.note = None;
                self.dock = Dock::Editor;
                self.panes.collapsed = false;
            }
            Some(paint::Press::Track(_)) | None => {}
        }
    }

    fn ghost_schedule(&mut self, ctx: &Context, changed: bool) {
        // During a drag keep only the latest anchor. Snapshot once on release.
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let now = ctx.input(|i| i.time);
        if let Some(anchor) = self.ghost.trigger.take() {
            self.ghost.preview = None;
            let asked = std::mem::take(&mut self.ghost.asked);
            if matches!(anchor, Anchor::Lyric(..)) && asked {
                self.ghost.caret = true;
            }
            if !self.ghost_valid(ctx, anchor) {
                return;
            }
            let delay = if matches!(anchor, Anchor::Lyric(..)) {
                LYRIC_DELAY_SECONDS
            } else {
                EDIT_DELAY_SECONDS
            };
            self.ghost.preview = Some(Preview {
                anchor,
                project: self.project.clone(),
                selection: self.selection(),
                workspace: self.workspace.id,
                due: now + if asked { 0. } else { delay },
                worker: None,
                ideas: vec![],
                index: 0,
                asked,
                announced: false,
            });
        }
        let Some(v) = &self.ghost.preview else { return };
        if !self.ghost_valid(ctx, v.anchor)
            || v.workspace != self.workspace.id
            || (changed && v.project != self.project)
        {
            self.ghost.preview = None;
            return;
        }
        let v = self.ghost.preview.as_mut().unwrap();
        if let Some(idea) = v.current() {
            if !v.announced && self.ghost.visible.get() {
                let next = Command::IdeaOn.hint(&self.producer);
                let more = if v.ideas.len() > 1 && !next.is_empty() {
                    format!(" · {next} for {}/{}", v.index + 1, v.ideas.len())
                } else {
                    String::new()
                };
                self.status = format!(
                    shortcut!("{} · Tab accepts, ", "Right", " takes {}{}, Esc dismisses"),
                    idea.title,
                    if idea.text.is_empty() {
                        "one bar"
                    } else {
                        "one word"
                    },
                    more
                );
                v.announced = true;
            }
            return;
        }
        if now < v.due {
            ctx.request_repaint_after(Duration::from_secs_f64(v.due - now));
            return;
        }
        if let Some(rx) = &v.worker {
            match rx.try_recv() {
                Ok(ideas) if !ideas.is_empty() => {
                    v.ideas = ideas;
                    v.index = 0;
                    self.ghost.reveal = v.asked;
                    ctx.request_repaint()
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    if v.asked {
                        self.status = "Nothing to suggest here yet. Add a few notes first.".into();
                    }
                    self.ghost.preview = None
                }
            }
        } else {
            // The receiver is the request token. Discarding it makes even a
            // worker that finishes after undo or a tab switch harmless.
            let (tx, rx) = mpsc::channel();
            v.worker = Some(rx);
            let ctx = ctx.clone();
            let (a, p, s) = (v.anchor, v.project.clone(), v.selection);
            std::thread::spawn(move || {
                if tx.send(a.predict(&p, s)).is_ok() {
                    ctx.request_repaint()
                }
            });
        }
    }
}

impl Ghost {
    pub(super) fn active(&self) -> bool {
        self.preview.is_some()
    }
}
