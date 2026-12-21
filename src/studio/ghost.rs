//! Schedule, display and accept suggestions tied to the current editor selection.

use super::*;
use crate::suggest::{self, LastAction, Suggestion};
use std::{cell::Cell, sync::mpsc, time::Duration};

const LYRIC_DELAY_SECONDS: f64 = 0.12;
const EDIT_DELAY_SECONDS: f64 = 0.02;

#[derive(Clone, Copy)]
enum Anchor {
    Roll(f32, Option<u8>, bool),
    Lyric(usize, Id),
    Arrange(f32, Option<usize>, bool),
}

impl Anchor {
    fn surface(self) -> usize {
        match self {
            Self::Roll(_, _, true) => 0,
            Self::Roll(..) => 1,
            Self::Lyric(..) => 2,
            Self::Arrange(..) => 3,
        }
    }

    fn predict(self, mut p: Project, s: Selection) -> Option<Suggestion> {
        match self {
            Self::Roll(b, lane, true) => match lane {
                Some(_) => suggest::suggest_drum_lane(&p, s.track, s.clip?, b, lane),
                None => suggest::suggest_drum_steps(&p, s.track, s.clip?, b),
            },
            Self::Roll(b, _, false) => suggest::suggest_notes(&p, s.track, s.clip?, b),
            Self::Lyric(i, _) => suggest::suggest_lyric(&p, i),
            Self::Arrange(b, t, boundary) => {
                let action = if let Some(i) = t {
                    let clips = &mut p.tracks.get_mut(i)?.clips;
                    if clips.len() != 1 || !clips[0].notes.is_empty() || clips[0].sample.is_some() {
                        return None;
                    }
                    clips.clear();
                    LastAction::AddedTrack(i)
                } else if boundary {
                    LastAction::Boundary
                } else {
                    LastAction::ExtendedSection
                };
                suggest::suggest_arrangement(&p, b, action)
            }
        }
    }
}

struct Preview {
    anchor: Anchor,
    project: Project,
    selection: Selection,
    due: f64,
    worker: Option<mpsc::Receiver<Option<Suggestion>>>,
    result: Option<Suggestion>,
    announced: bool,
}

#[derive(Default)]
pub(crate) struct Ghost {
    trigger: Option<Anchor>,
    preview: Option<Preview>,
    visible: Cell<bool>,
    caret: bool,
    accepted: u8,
}

impl Ghost {
    pub(super) fn invalidate(&mut self) {
        self.trigger = None;
        self.preview = None;
        self.visible.set(false);
    }

    pub(crate) fn roll(&mut self, b: f32, lane: Option<u8>, drums: bool) {
        self.trigger = Some(Anchor::Roll(b, lane, drums))
    }

    pub(crate) fn arrange(&mut self, b: f32, t: Option<usize>, boundary: bool) {
        self.trigger = Some(Anchor::Arrange(b, t, boundary))
    }

    fn result(&self) -> Option<&Suggestion> {
        self.preview.as_ref()?.result.as_ref()
    }

    fn hint(&self, p: &Painter, r: Rect) {
        if !p.clip_rect().intersects(r) || self.visible.replace(true) {
            return;
        }
        if self.accepted < 4 {
            let at = r.left_top().max(p.clip_rect().min + vec2(2., 15.));
            p.text(
                at,
                Align2::LEFT_BOTTOM,
                "Tab to accept",
                FontId::proportional(11.),
                DIM.gamma_multiply(1. - self.accepted as f32 * 0.22),
            );
        }
    }

    fn outline(&self, p: &Painter, r: Rect) {
        p.rect_filled(r, 2., ACCENT.gamma_multiply(0.26));
        p.rect_stroke(
            r,
            2.,
            Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.65)),
            StrokeKind::Inside,
        );
        self.hint(p, r)
    }

    pub(crate) fn notes(
        &self,
        p: &Painter,
        o: Pos2,
        scale: f32,
        row: f32,
        lane: impl Fn(u8) -> i32,
        snap: Option<f32>,
    ) {
        if let Some(Suggestion::Add(_, _, notes)) = self.result() {
            for n in notes {
                let i = lane(n.pitch);
                if i >= 0 {
                    self.outline(
                        p,
                        Rect::from_min_size(
                            o + vec2(n.start * scale + 1., i as f32 * row + 1.),
                            vec2((snap.unwrap_or(n.duration) * scale - 2.).max(3.), row - 2.),
                        ),
                    )
                }
            }
        }
    }

    pub(crate) fn clips(&self, p: &Painter, o: Pos2, scale: f32, row: f32) {
        if let Some(Suggestion::Clips(clips)) = self.result() {
            for (i, c) in clips {
                let r = Rect::from_min_size(
                    o + vec2(c.start * scale + 1., *i as f32 * row + 3.),
                    vec2(c.length * scale - 2., row - 6.),
                );
                p.rect_stroke(
                    r,
                    4.,
                    Stroke::new(1.5_f32, ACCENT.gamma_multiply(0.7)),
                    StrokeKind::Inside,
                );
                p.with_clip_rect(p.clip_rect().intersect(r)).text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    &c.name,
                    FontId::proportional(13.),
                    ACCENT,
                );
                self.hint(p, r)
            }
        }
    }

    pub(crate) fn label(&self, p: &Painter, o: Pos2, scale: f32) {
        if let Some(Suggestion::Label(c)) = self.result() {
            let r = p.text(
                o + vec2(c.start * scale, 4.),
                Align2::LEFT_TOP,
                &c.text,
                FontId::proportional(13.),
                DIM,
            );
            self.hint(p, r)
        }
    }

    pub(crate) fn lyric(
        &mut self,
        ui: &Ui,
        body: Rect,
        index: usize,
        out: &text_edit::TextEditOutput,
        draft: &str,
    ) {
        self.caret = true;
        if out.response.changed() {
            self.trigger = Some(Anchor::Lyric(index, out.response.id));
            return;
        }
        if let Some(Suggestion::Append(i, s)) = self.result()
            && *i == index
        {
            let mut job = text::LayoutJob::default();
            job.wrap.max_width = out.galley.job.wrap.max_width;
            let font_id = FontId::proportional(17.);
            job.append(
                draft,
                0.,
                TextFormat {
                    font_id: font_id.clone(),
                    color: Color32::TRANSPARENT,
                    ..Default::default()
                },
            );
            job.append(
                s,
                0.,
                TextFormat {
                    font_id,
                    color: DIM,
                    italics: true,
                    ..Default::default()
                },
            );
            let p = ui
                .painter()
                .with_clip_rect(body.intersect(out.text_clip_rect));
            let g = p.layout_job(job);
            let end = g
                .pos_from_cursor(eframe::egui::text::CCursor::new(draft.chars().count()))
                .translate(out.galley_pos.to_vec2());
            p.galley(out.galley_pos, g, DIM);
            self.hint(&p, end.expand(1.));
            if self.visible.get() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        out.response.id,
                        EventFilter {
                            tab: true,
                            escape: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                        },
                    )
                });
            }
        }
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
            || self.producer.preview().is_some()
            || (self.capture.is_none() && !ctx.input(|i| i.focused))
        {
            return false;
        }
        let focus = ctx.memory(|m| m.focused());
        match a {
            Anchor::Lyric(i, id) => {
                self.dock == Dock::Cues
                    && self.selected_cue == i
                    && self.ghost.caret
                    && focus == Some(id)
            }
            Anchor::Roll(..) => {
                self.dock == Dock::Editor && !self.panes.collapsed && focus.is_none()
            }
            Anchor::Arrange(..) => focus.is_none(),
        }
    }

    pub(super) fn ghost_keys(&mut self, ctx: &Context) {
        let visible = self.ghost.visible.replace(false);
        let Some(v) = &self.ghost.preview else { return };
        let s = v.selection;
        if !self.ghost_valid(ctx, v.anchor)
            || self.track != s.track
            || self.clip != s.clip
            || self.note != s.note
            || (ctx.input(|i| i.key_pressed(Key::Tab) || i.key_pressed(Key::ArrowRight))
                && self.project != v.project)
            || ctx.input(|i| {
                i.pointer.any_pressed()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::Ime(_) | Event::Text(_)))
            })
        {
            self.ghost.preview = None;
            return;
        }
        self.ghost.caret = false;
        if !visible {
            return;
        }
        let key = ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                Some(false)
            } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                Some(true)
            } else {
                None
            }
        });
        let partial =
            key.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::ArrowRight));
        if key.is_none() && !partial {
            return;
        }
        let mut v = self.ghost.preview.take().unwrap();
        if key == Some(false) {
            return;
        }
        let Some(mut result) = v.result.take() else {
            return;
        };
        let mut next = self.project.clone();
        let rest = apply(&mut next, v.anchor, &mut result, partial);
        if next.validate().is_err() || next == self.project {
            return;
        }
        self.history.finish();
        self.project = next;
        self.ghost.accepted = self.ghost.accepted.saturating_add(1);
        if rest {
            v.project = self.project.clone();
            v.result = Some(result);
            self.ghost.preview = Some(v);
        }
        ctx.request_repaint();
    }
    // Hidden screenshot windows have no keyboard focus. Resolve the real prediction
    // synchronously so the capture never races the interactive debounce timer.
    pub(super) fn capture_chord_hint(&mut self, beat: f32, accept: bool) {
        let anchor = Anchor::Roll(beat, None, false);
        let selection = self.selection();
        let Some(mut result) = anchor.predict(self.project.clone(), selection) else {
            return;
        };
        if accept {
            apply(&mut self.project, anchor, &mut result, false);
            return;
        }
        self.ghost.preview = Some(Preview {
            anchor,
            selection,
            project: self.project.clone(),
            due: 0.,
            worker: None,
            result: Some(result),
            announced: true,
        });
    }

    /// Schedule a preview after input settles and poll its worker without blocking the UI.
    pub(super) fn ghost_update(&mut self, ctx: &Context, changed: bool) {
        // During a drag keep only the latest anchor. Snapshot once on release.
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let now = ctx.input(|i| i.time);
        if let Some(anchor) = self.ghost.trigger.take() {
            self.ghost.preview = None;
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
                due: now + delay,
                worker: None,
                result: None,
                announced: false,
            });
        }
        let Some(v) = &self.ghost.preview else { return };
        if !self.ghost_valid(ctx, v.anchor) || (changed && v.project != self.project) {
            self.ghost.preview = None;
            return;
        }
        let v = self.ghost.preview.as_mut().unwrap();
        if let Some(result) = &v.result {
            if !v.announced && self.ghost.visible.get() {
                let description = match result {
                    Suggestion::Add(_, _, notes) => format!("Add {} notes", notes.len()),
                    Suggestion::Append(..) => "Continue lyric".to_owned(),
                    Suggestion::Clips(clips) => format!("Add {} clips", clips.len()),
                    Suggestion::Label(c) => format!("Mark {}", c.text),
                };
                self.status = format!("{description} · Tab to accept · Esc to dismiss");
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
                Ok(Some(result)) => {
                    v.result = Some(result);
                    ctx.request_repaint()
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => self.ghost.preview = None,
            }
        } else {
            // The receiver is the request token. Discarding it makes even a
            // worker that finishes after undo or a tab switch harmless.
            let (tx, rx) = mpsc::channel();
            v.worker = Some(rx);
            let ctx = ctx.clone();
            let (a, p, s) = (v.anchor, v.project.clone(), v.selection);
            std::thread::spawn(move || {
                if tx.send(a.predict(p, s)).is_ok() {
                    ctx.request_repaint()
                }
            });
        }
    }
}

// Mutate a private candidate and keep only the unaccepted suffix in the preview.
fn apply(p: &mut Project, anchor: Anchor, result: &mut Suggestion, partial: bool) -> bool {
    match result {
        Suggestion::Add(t, c, notes) => {
            let first = notes
                .iter()
                .map(|n| n.start)
                .min_by(f32::total_cmp)
                .unwrap_or_default();
            let kit = matches!(anchor, Anchor::Roll(_, None, true));
            let clip = &mut p.tracks[*t].clips[*c];
            notes.retain(|n| {
                if partial && !kit && n.start != first {
                    return true;
                }
                clip.add(n.pitch, n.start, n.duration, n.velocity);
                false
            });
            !notes.is_empty()
        }
        Suggestion::Append(i, text) => {
            let cut = if partial {
                let skip = text.len() - text.trim_start().len();
                text[skip..]
                    .find(char::is_whitespace)
                    .map_or(text.len(), |n| skip + n)
            } else {
                text.len()
            };
            p.cues[*i].text.push_str(&text[..cut]);
            text.drain(..cut);
            !text.is_empty()
        }
        Suggestion::Label(c) => {
            p.cues.push(c.clone());
            false
        }
        Suggestion::Clips(clips) => {
            if let Anchor::Arrange(_, Some(i), _) = anchor {
                p.tracks[i].clips.clear()
            }
            let start = clips
                .iter()
                .map(|(_, c)| c.start)
                .min_by(f32::total_cmp)
                .unwrap_or_default();
            let end = if partial {
                p.meter.bar_end(p.meter.bar_at(start))
            } else {
                f32::INFINITY
            };
            clips.retain_mut(|(i, c)| {
                if c.start >= end {
                    return true;
                }
                let mut part = c.clone();
                let split = c.end() > end;
                if split {
                    c.id = crate::model::ObjectId::new();
                    let len = end - c.start;
                    part.length = len;
                    let notes = std::mem::take(&mut part.notes);
                    c.notes.clear();
                    for n in notes.iter() {
                        if n.start < len && (len - n.start) >= MIN_NOTE_BEATS {
                            part.add(n.pitch, n.start, n.duration.min(len - n.start), n.velocity)
                        }
                        let tail = n.start + n.duration - len.max(n.start);
                        if tail >= MIN_NOTE_BEATS {
                            c.add(n.pitch, (n.start - len).max(0.), tail, n.velocity)
                        }
                    }
                    c.start = end;
                    c.length -= len;
                }
                p.tracks[*i].clips.push(part);
                split
            });
            !clips.is_empty()
        }
    }
}

#[cfg(test)]
impl Ghost {
    pub(super) fn active(&self) -> bool {
        self.preview.is_some()
    }
}

#[test]
fn partial_section_preserves_crossing_notes() {
    let mut p = Project::demo();
    p.tracks[0].clips.clear();
    let mut c = Clip::new("Return", 0., 8.);
    c.add(36, 3., 2., 0.8);
    let mut suggestion = Suggestion::Clips(vec![(0, c)]);
    let anchor = Anchor::Arrange(0., None, false);
    assert!(apply(&mut p, anchor, &mut suggestion, true));
    assert!(!apply(&mut p, anchor, &mut suggestion, true));
    let clips = &p.tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].notes[0].duration, 1.);
    assert_eq!(clips[1].start, 4.);
    assert_eq!(clips[1].notes[0], Note::new(36, 0., 1., 0.8));
    p.validate().unwrap();
}
