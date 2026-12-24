//! The Find and replace window.
use super::*;
use crate::edit::{self, Hit};
use crate::model::{parse_pitch, pitch_name_in};

/// A place in the song to show.
pub(super) struct Jump {
    pub track: Option<usize>,
    pub clip: Option<usize>,
    pub beat: f32,
    /// Keep the window open, to go on to the next result.
    pub stay: bool,
}
#[derive(Clone)]
pub(super) struct Search {
    from: String,
    to: String,
    case: bool,
    pitch: u8,
    target: u8,
    /// The result last stepped to.
    at: Option<usize>,
}
impl Default for Search {
    fn default() -> Self {
        Self {
            from: String::new(),
            to: String::new(),
            case: false,
            pitch: 60,
            target: 60,
            at: None,
        }
    }
}

/// A note by name, or typed as a name or number.
fn note(ui: &mut Ui, pitch: &mut u8, key: &str) -> Response {
    let key = key.to_owned();
    ui.add(
        DragValue::new(pitch)
            .range(0..=127)
            .speed(0.1)
            .custom_formatter(move |n, _| pitch_name_in(n as u8, &key))
            .custom_parser(|s| parse_pitch(s).map(f64::from)),
    )
    .on_hover_text("Type a note such as F#3, or drag")
}
fn total(hits: &[Hit]) -> usize {
    hits.iter().map(|h| h.count).sum()
}

impl Search {
    pub fn ui(&mut self, ui: &mut Ui, s: &mut Studio) -> Option<Jump> {
        let mut step = 0;
        let before = (self.from.clone(), self.case, self.pitch);
        let key = s.project.key_at(s.cursor_beat()).to_owned();
        ui.horizontal(|ui| {
            label(ui, "Find");
            let from = field(ui, &mut self.from, 110., 80);
            if from.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = if ui.input(|i| i.modifiers.shift) {
                    -1
                } else {
                    1
                };
                from.request_focus();
            }
            label(ui, "With");
            field(ui, &mut self.to, 125., 80);
        });
        let texts = edit::find_text(&s.project, &self.from, self.case);
        ui.horizontal(|ui| {
            let n = total(&texts);
            let replace = InkButton::new(if n > 0 {
                format!("Replace {n}")
            } else {
                "Replace".into()
            });
            if ui.add_enabled(n > 0, replace).clicked() {
                s.arrange_edit(|p| edit::replace_text(p, &self.from, &self.to, self.case));
            }
            ui.add(switch(&mut self.case, "Match case", MINT));
        });
        let notes = edit::find_pitch(&s.project, self.pitch);
        ui.horizontal(|ui| {
            label(ui, "Note");
            note(ui, &mut self.pitch, &key);
            label(ui, "With");
            note(ui, &mut self.target, &key);
            let n = total(&notes);
            let replace = InkButton::new(if n > 0 {
                format!("Replace {n}")
            } else {
                "Replace".into()
            });
            let useful = n > 0 && self.target != self.pitch;
            if ui.add_enabled(useful, replace).clicked() {
                s.arrange_edit(|p| edit::replace_pitch(p, self.pitch, self.target));
            }
        });
        if before != (self.from.clone(), self.case, self.pitch) {
            self.at = None;
        }
        let text = !self.from.is_empty();
        let hits = if text { &texts } else { &notes };
        ui.separator();
        ui.horizontal(|ui| {
            let what = if text { "match" } else { "note" };
            label(
                ui,
                &match (total(hits), text) {
                    (0, _) => format!("No {}", if text { "matches" } else { "notes" }),
                    (1, _) => format!("1 {what}"),
                    (n, true) => format!("{n} matches"),
                    (n, false) => format!("{n} notes"),
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!hits.is_empty(), |ui| {
                    if ui
                        .ink_button("Next")
                        .on_hover_text("Enter in the Find field")
                        .clicked()
                    {
                        step = 1;
                    }
                    if ui
                        .ink_button("Previous")
                        .on_hover_text("Shift+Enter in the Find field")
                        .clicked()
                    {
                        step = -1;
                    }
                });
            });
        });
        let mut jump = None;
        let go = |h: &Hit, stay| Jump {
            track: h.track,
            clip: h.clip,
            beat: h.beat,
            stay,
        };
        if step != 0 && !hits.is_empty() {
            let last = hits.len() - 1;
            let at = match (self.at, step) {
                (None, 1) => 0,
                (None, _) | (Some(0), -1) => last,
                (Some(i), 1) if i >= last => 0,
                (Some(i), 1) => i + 1,
                (Some(i), _) => (i - 1).min(last),
            };
            self.at = Some(at);
            jump = Some(go(&hits[at], true));
        }
        ScrollArea::vertical().max_height(260.).show(ui, |ui| {
            for (i, h) in hits.iter().enumerate() {
                let bar = s.project.meter.bar_at(h.beat);
                let mut row = match h.track.and_then(|i| s.project.tracks.get(i)) {
                    Some(t) if h.clip.is_some() => format!("Bar {bar} · {} · {}", t.name, h.text),
                    Some(_) => format!("Track · {}", h.text),
                    None => format!("Bar {bar} · {}", h.text),
                };
                if h.count > 1 {
                    row += &format!(" · {}", h.count);
                }
                let current = self.at == Some(i);
                let hit = ui.add(InkButton::selectable(current, row).wrap());
                if current && step != 0 {
                    hit.scroll_to_me(None);
                }
                if hit.clicked() {
                    self.at = Some(i);
                    jump = Some(go(h, false));
                }
            }
        });
        jump
    }
}
