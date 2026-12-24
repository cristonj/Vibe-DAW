//! Piano roll commands, clipboard operations and note transformations.

use super::clipboard::Clipboard;
use super::*;
use crate::studio::shortcuts::Command as KeyCommand;
use Command::*;

pub(super) enum Command {
    Action(&'static str),
    Transpose(i16),
    Velocity(f32),
    SetExpression(Expression, Expression),
    Color(u8),
    SelectColor(u8),
    Advanced(tools_ui::Operation),
    Clear,
    Tap,
    Tool(tools::Edit),
}

/// The ink of a note group. Fifteen hues around the circle, starting at red.
pub(super) fn note_color(k: u8, track: Color32) -> Color32 {
    if k == 0 {
        return track;
    }
    let hue = f32::from(k - 1) / f32::from(NOTE_COLORS);
    ecolor::Hsva::new(hue, 0.68, 0.98, 1.).into()
}

pub(super) fn show(
    hit: &Response,
    note: Option<&Note>,
    out: &mut Option<Command>,
    studio: &Studio,
) {
    if let Some(pos) = menu::opening_position(hit) {
        hit.ctx
            .data_mut(|d| d.insert_temp(hit.id.with("here"), pos));
    }
    crate::skin::context_menu(hit, |ui| {
        let empty = (!matches!(Clipboard::read(ui.ctx()), Some(Clipboard::Notes(_))))
            .then_some("Copy notes first");
        let items: &[&'static str] = if note.is_some() {
            &[
                "Cut",
                "Copy",
                "Paste",
                "Duplicate",
                "Delete",
                "Select all",
                "Quantize",
                "Legato",
                "Reverse selection",
            ]
        } else {
            &["Paste here", "Select all", "Audition key"]
        };
        for &name in items {
            let key = match name {
                "Cut" => command_key("X"),
                "Copy" => command_key("C"),
                "Paste" => command_key("V"),
                "Select all" => command_key("A"),
                "Duplicate" => studio.key_hint(KeyCommand::Duplicate),
                "Delete" => studio.key_hint(KeyCommand::Delete),
                _ => String::new(),
            };
            let disabled = empty.filter(|_| name.starts_with("Paste"));
            if menu_row(ui, name, &key, disabled, vec2(174., 23.)) {
                *out = Some(Action(name));
            }
        }
        tools_ui::submenu(ui, "Tools", |ui| tools_ui::controls(ui, studio, out));
        if let Some(n) = note {
            tools_ui::submenu(ui, "Expression", |ui| {
                let mut e = n.expression;
                super::roll::expression::fields(ui, &mut e);
                if e != n.expression {
                    *out = Some(Command::SetExpression(n.expression, e));
                }
            });
            tools_ui::submenu(ui, "Color", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(168.);
                    ui.spacing_mut().item_spacing = vec2(6., 6.);
                    let track = &studio.project.tracks[studio.track];
                    let own = tint(track.tint, color(studio.track));
                    for k in 0..=NOTE_COLORS {
                        let (r, hit) = ui.allocate_exact_size(vec2(15., 15.), Sense::click());
                        ui.painter().rect_filled(r, 4., note_color(k, own));
                        if k == n.color || hit.hovered() {
                            ui.painter().rect_stroke(
                                r.expand(2.),
                                5.,
                                Stroke::new(1.5_f32, FG),
                                StrokeKind::Inside,
                            );
                        }
                        let name = if k == 0 {
                            "Track color".to_owned()
                        } else {
                            format!("Color {k}")
                        };
                        hit.widget_info(|| {
                            WidgetInfo::selected(WidgetType::RadioButton, true, k == n.color, &name)
                        });
                        if hit.on_hover_text(name).clicked() {
                            *out = Some(Command::Color(k));
                            ui.close();
                        }
                    }
                });
                if menu_item(ui, "Select notes in this color", None) {
                    *out = Some(SelectColor(n.color));
                }
            });
            ui.separator();
            for (name, delta) in [
                ("Transpose +1 semitone", 1),
                ("Transpose −1 semitone", -1),
                ("Transpose +1 octave", 12),
                ("Transpose −1 octave", -12),
            ] {
                if menu_item(ui, name, None) {
                    *out = Some(Transpose(delta));
                }
            }
            let mut v = n.velocity;
            number_entry(ui, "Set velocity…", &mut v, 0.0..=1.);
            if v != n.velocity {
                *out = Some(Velocity(v));
            }
        }
    });
}

fn bounds(notes: &[Note]) -> (f32, f32) {
    notes.iter().fold((f32::INFINITY, 0_f32), |(a, b), n| {
        (a.min(n.start), b.max(n.start + n.duration))
    })
}

fn transform(
    notes: &mut [Note],
    indices: std::ops::Range<usize>,
    cmd: Command,
    length: f32,
    quantize: impl Fn(f32) -> f32,
) {
    let (a, b) = bounds(&notes[indices.clone()]);
    for i in indices {
        let mut n = notes[i];
        match cmd {
            Transpose(d) => n.pitch = (n.pitch as i16 + d).clamp(0, 127) as u8,
            Velocity(v) => n.velocity = v,
            Color(k) => n.color = k,
            Action("Quantize") => {
                n.start = quantize(n.start).clamp(0., (length - n.duration).max(0.))
            }
            Action("Reverse selection") => n.start = (a + b - n.start - n.duration).max(0.),
            Action("Legato") => {
                if let Some(end) = notes
                    .iter()
                    .map(|k| k.start)
                    .filter(|&x| x > n.start)
                    .min_by(f32::total_cmp)
                {
                    n.duration = (end - n.start).max(MIN_NOTE_BEATS);
                }
            }
            _ => {}
        }
        notes[i] = n;
    }
}

impl Studio {
    pub(super) fn note_command(
        &mut self,
        cmd: Command,
        ctx: &Context,
        beat: f32,
        pitch: u8,
        audition: &mut Option<(u8, f32)>,
    ) {
        if matches!(cmd, Action("Audition key")) {
            *audition = Some((pitch, self.velocity));
            return;
        }
        match cmd {
            SetExpression(old, new) => {
                super::roll::expression::apply(self, old, new);
                return;
            }
            Advanced(op) => {
                self.advanced(op);
                return;
            }
            SelectColor(k) => {
                let notes = &self.selected().unwrap().notes;
                let same = notes.iter().enumerate().filter(|(_, n)| n.color == k);
                self.notes_selected = same.map(|(i, _)| i).collect();
                self.note = self.notes_selected.first().copied();
                return;
            }
            Clear => {
                self.note = None;
                self.notes_selected.clear();
                return;
            }
            Tool(edit) => {
                self.apply_tool(edit);
                return;
            }
            Action(name @ ("Paste" | "Paste here")) => {
                if let Some(Clipboard::Notes(notes)) = Clipboard::read(ctx) {
                    let here = name == "Paste here";
                    self.paste_notes(&notes, if here { beat } else { self.paste_beat() });
                }
                return;
            }
            Action("Copy" | "Cut") => self.copy_notes(ctx),
            Tap => {
                self.tap_tempo(ctx, self.cursor_beat());
                return;
            }
            _ => {}
        }
        let snap = self.snap;
        let meter = self.project.meter.clone();
        let indices = self.note_indices();
        let c = self.selected_mut().unwrap();
        let notes = &mut c.notes;
        let mut subset: Vec<_> = indices.iter().map(|&i| notes[i]).collect();
        match cmd {
            Action("Select all") => {
                let any = !notes.is_empty();
                self.notes_selected = (0..notes.len()).collect();
                self.note = any.then_some(0);
            }
            Action(name @ ("Copy" | "Cut" | "Delete")) => {
                if name != "Copy" {
                    for i in indices.into_iter().rev() {
                        notes.remove(i);
                    }
                    self.note = None;
                    self.notes_selected.clear();
                }
            }
            Action("Duplicate") => {
                let mut copy = subset;
                let (a, b) = bounds(&copy);
                let at = b;
                if copy.is_empty() || at < 0. || at + b - a > c.length + 0.00001 {
                    self.status = "Notes do not fit in this clip".into();
                    return;
                }
                for n in &mut copy {
                    n.start = (n.start - a) + at;
                }
                let first = notes.len();
                notes.extend(copy);
                self.notes_selected = (first..notes.len()).collect();
                self.note = Some(first);
            }
            _ => {
                transform(&mut subset, 0..indices.len(), cmd, c.length, |x| {
                    snap.snap(&meter, c.start, c.start + x) - c.start
                });
                for (i, n) in indices.into_iter().zip(subset) {
                    notes[i] = n;
                }
            }
        }
    }
}

#[test]
fn note_transform_preserves_chords_and_bounds() {
    let mut notes = [
        Note::new(120, 0., 0.25, 0.8),
        Note::new(60, 0., 0.25, 0.8),
        Note::new(62, 1., 0.5, 0.8),
    ];
    transform(&mut notes, 0..3, Action("Legato"), 2., |x| x);
    assert_eq!(notes[1].duration, 1.);
    transform(&mut notes, 0..3, Transpose(12), 2., |x| x);
    assert_eq!(notes[0].pitch, 127);
    transform(&mut notes, 0..3, Action("Reverse selection"), 2., |x| x);
    assert_eq!(notes[2].start, 0.);
}
