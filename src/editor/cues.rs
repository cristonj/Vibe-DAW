//! Notes and lyrics. A position-ordered list on the left selects the cue that
//! the writing area on the right edits. Project order never changes here: the
//! list sorts indices, so `selected_cue` stays valid for the timeline and undo.
use super::*;
mod exchange;
mod words;
use eframe::egui::text::{LayoutJob, TextWrapping};
use std::{borrow::Cow, ops::Range};
pub(crate) use words::{reconcile, spread};

const TEXT_LIMIT: usize = 4096;
const CUE_LIMIT: usize = 4096;
const HEAD: f32 = 30.;
const GAP: f32 = 10.;
const ROW: f32 = 36.;

#[derive(Clone, Copy)]
enum Act {
    Add { lyric: bool },
    Select(usize),
    Seek(usize),
    Remove(usize),
}

/// View state between frames. It lives in egui memory and is never saved.
#[derive(Clone, Default)]
struct Workspace {
    meter: MeterMap,
    cues: SharedList<Cue>,
    order: Vec<usize>,
    /// A position field is being typed in or dragged, so rows hold still.
    adjusting: bool,
    reveal: bool,
    focus: bool,
    edited: Option<usize>,
    text: String,
    unit: usize,
    split: usize,
    pasting: bool,
}
impl Workspace {
    fn arrange(&mut self, cues: &SharedList<Cue>) {
        if self.order.len() == cues.len() && (self.adjusting || std::ptr::eq(&*self.cues, &**cues))
        {
            return;
        }
        let mut order: Vec<_> = (0..cues.len()).collect();
        order.sort_by(|&a, &b| cues[a].start.total_cmp(&cues[b].start));
        self.reveal |= order != self.order;
        self.order = order;
        self.cues = cues.clone();
    }
    /// The cue to select once `index` is gone, numbered as it will be then.
    fn after_removing(&self, index: usize) -> usize {
        let Some(at) = self.order.iter().position(|&i| i == index) else {
            return 0;
        };
        self.order
            .get(at + 1)
            .or_else(|| self.order.get(at.checked_sub(1)?))
            .map_or(0, |&i| i - usize::from(i > index))
    }
}

/// Borrows the cue until the first keystroke, and keeps it within the byte
/// limit that projects are validated against.
struct Draft<'a>(Cow<'a, str>);
impl TextBuffer for Draft<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        &self.0
    }
    fn insert_text(&mut self, text: &str, char_index: usize) -> usize {
        let text = fit(text, TEXT_LIMIT.saturating_sub(self.0.len()));
        if text.is_empty() {
            return 0;
        }
        self.0.insert_text(text, char_index)
    }
    fn delete_char_range(&mut self, char_range: Range<usize>) {
        self.0.delete_char_range(char_range)
    }
    fn clear(&mut self) {
        self.0 = Cow::Owned(String::new())
    }
    fn replace_with(&mut self, text: &str) {
        self.0 = Cow::Owned(fit(text, TEXT_LIMIT).to_owned())
    }
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Draft<'static>>()
    }
}

/// The longest prefix of at most `max` bytes that ends between characters.
fn fit(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1
    }
    &s[..end]
}
/// Project beats count from zero. People count bars and beats from one.
fn bar_beat(meter: &MeterMap, start: f32) -> (u32, f64) {
    let q = start.clamp(0., MAX_BEATS);
    let bar = meter.bar_at(q);
    let sig = meter.signature_at(q);
    let units = f64::from((q - meter.bar_start(bar)) / sig.unit());
    let steps = (units * 1000.).round() as u32;
    if steps == u32::from(sig.numerator) * 1000 {
        (bar + 1, 1.)
    } else {
        (bar, f64::from(steps + 1000) / 1000.)
    }
}
fn start_at(meter: &MeterMap, bar: u32, beat: f64) -> f32 {
    let start = meter.bar_start(bar);
    let sig = meter.signature_at(start);
    let offset = (beat - 1.).clamp(0., f64::from(sig.numerator) - 0.001);
    (start + offset as f32 * sig.unit()).min(MAX_BEATS)
}
/// Bar and beat, plus the sixteenth when it falls between beats.
fn place(meter: &MeterMap, start: f32) -> String {
    let (bar, beat, part) = meter.parts(start);
    if (start - meter.bar_start(bar)) % meter.signature_at(start).unit() == 0. {
        format!("{bar}.{beat}")
    } else {
        format!("{bar}.{beat}.{part}")
    }
}
fn spoken(meter: &MeterMap, start: f32) -> String {
    let (bar, beat) = bar_beat(meter, start);
    format!("bar {bar}, beat {beat}")
}
fn accent(lyric: bool) -> Color32 {
    if lyric {
        VIOLET.lerp_to_gamma(FG, 0.32)
    } else {
        AMBER
    }
}
fn first_line(s: &str) -> Option<&str> {
    s.lines().map(str::trim).find(|l| !l.is_empty())
}
fn pane(ui: &mut Ui, name: impl std::hash::Hash, r: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().id_salt(name).max_rect(r).layout(layout))
}

impl Studio {
    pub(super) fn cues(&mut self, ui: &mut Ui) {
        let id = ui.id().with("cue workspace");
        let mut view = ui.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Workspace>(id)));
        // A shared snapshot: no text is copied.
        let cues = self.project.cues.clone();
        view.meter = self.project.meter.clone();
        view.arrange(&cues);
        self.selected_cue = self.selected_cue.min(cues.len().saturating_sub(1));
        if !self.cues_selected.contains(&self.selected_cue) {
            self.cues_selected.clear();
        }
        let index = self.selected_cue;
        view.reveal |= view.edited != Some(index);

        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let split = area.left() + (area.width() * 0.32).clamp(212., 340.);
        let left = Rect::from_min_max(area.min, pos2(split, area.bottom()));
        let right = Rect::from_min_max(pos2(split + 26., area.top()), area.max);
        line(
            ui.painter(),
            pos2(split + 12., area.top()),
            pos2(split + 12., area.bottom()),
            BORDER,
        );

        let mut act = None;
        let mut edited = None;
        let mut chosen = self.cues_selected.clone();
        chosen.insert(index);
        let picked = &mut chosen;
        cue_list(
            ui,
            left,
            self.cursor_beat(),
            index,
            picked,
            &mut view,
            &mut act,
        );
        if let Some(cue) = cues.get(index) {
            if cue.lyric {
                let mut panel = pane(ui, "line editor", right, Layout::top_down(Align::Min));
                ScrollArea::vertical()
                    .id_salt("line controls")
                    .show(&mut panel, |ui| {
                        let (r, _) = ui.allocate_exact_size(
                            vec2(
                                ui.available_width(),
                                if ui.available_width() < 390. {
                                    125.
                                } else {
                                    78.
                                },
                            ),
                            Sense::hover(),
                        );
                        edited =
                            cue_editor(ui, r, index, cue, &mut view, &mut act, &mut self.ghost);
                        let mut draft = edited.take().unwrap_or_else(|| cue.clone());
                        if draft.text != cue.text && !cue.words.is_empty() {
                            words::reconcile(&mut draft);
                        }
                        if self.capture_target("word-focus") {
                            view.unit = 2;
                        }
                        self.word_lane(ui, &mut draft, &mut view);
                        self.ghost.lines(ui, &self.project);
                        if &draft != cue {
                            edited = Some(draft);
                        }
                    });
            } else {
                edited = cue_editor(ui, right, index, cue, &mut view, &mut act, &mut self.ghost);
            }
        } else {
            view.adjusting = false;
            view.edited = None;
            let c = right.center();
            let p = ui.painter();
            centered_text(
                p,
                c - vec2(0., 12.),
                "Start with a note or a lyric",
                bold(17.),
                FG,
            );
            text(
                p,
                c + vec2(0., 14.),
                Align2::CENTER_CENTER,
                "It lands at the playhead. Move it whenever you like.",
                13.,
                DIM,
            );
        }

        // Selection changes last. A position that is still being typed commits
        // when its field loses focus, and must reach the cue it belongs to.
        if let Some(cue) = edited {
            self.project.cues[index] = cue
        }
        if let Some(act) = act {
            match act {
                Act::Add { lyric } => {
                    self.selected_cue = self.project.cues.len();
                    self.project.cues.push(Cue::new(
                        self.beat.clamp(0., MAX_BEATS),
                        String::new(),
                        lyric,
                    ));
                    view.focus = true
                }
                Act::Select(i) => {
                    self.selected_cue = i;
                    self.cues_selected = chosen;
                }
                Act::Seek(i) => {
                    self.selected_cue = i;
                    self.seek(self.project.cues[i].start)
                }
                Act::Remove(i) if self.cues_selected.len() > 1 => {
                    let n = self.cues_with(i).len();
                    self.remove_cues(i);
                    view.edited = None;
                    self.status = format!(shortcut!("Removed {} lines · ", "Z", " to undo"), n)
                }
                Act::Remove(i) => {
                    let lyric = self.project.cues.remove(i).lyric;
                    self.selected_cue = view.after_removing(i);
                    view.edited = None;
                    self.status = format!(
                        shortcut!("Removed {} · ", "Z", " to undo"),
                        if lyric { "lyric" } else { "note" }
                    )
                }
            }
            ui.ctx().request_repaint()
        }
        if std::mem::take(&mut view.pasting) || self.capture_target("paste-lyrics") {
            self.floating.lyrics.open = true;
            self.floating.lyrics.collapsed = false;
        }
        ui.data_mut(|d| *d.get_temp_mut_or_default::<Workspace>(id) = view);
    }
}

fn cue_list(
    ui: &mut Ui,
    r: Rect,
    playhead: f32,
    selected: usize,
    picked: &mut std::collections::BTreeSet<usize>,
    view: &mut Workspace,
    act: &mut Option<Act>,
) {
    let cues = &view.cues;
    let top = Rect::from_min_size(r.min, vec2(r.width(), HEAD));
    let mut head = pane(ui, "cue add", top, Layout::left_to_right(Align::Center));
    for (name, lyric) in [("Note", false), ("Lyric", true)] {
        let col = accent(lyric);
        let add = InkButton::new(RichText::new(name).font(bold(13.)).color(if lyric {
            BASE
        } else {
            col
        }))
        .leading(Icon::Plus, if lyric { BASE } else { col })
        .fill(PANEL.lerp_to_gamma(col, 0.14))
        .corner_radius(5.)
        .min_size(vec2(0., 28.));
        if head
            .add_enabled(
                cues.len() < CUE_LIMIT,
                if lyric { add.branded() } else { add },
            )
            .on_hover_ui(|ui| {
                ui.label(format!(
                    "Add at the playhead, {}",
                    spoken(&view.meter, playhead)
                ));
            })
            .on_disabled_hover_text("This project has the maximum number of cues")
            .clicked()
        {
            *act = Some(Act::Add { lyric })
        }
    }
    if head
        .add(InkButton::more().min_size(vec2(30., 28.)))
        .on_hover_text("Paste lyrics or exchange files")
        .clicked()
    {
        view.pasting = true;
    }
    let position = format!("at {}", place(&view.meter, playhead));
    if head.available_width() >= position.len() as f32 * 7. + 8. {
        text(
            ui.painter(),
            top.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            position,
            12.,
            DIM,
        );
    }

    let body = Rect::from_min_max(pos2(r.left(), top.bottom() + GAP), r.max);
    if cues.is_empty() {
        text(
            ui.painter(),
            body.min + vec2(2., 4.),
            Align2::LEFT_TOP,
            "Cues line up here in song order.",
            13.,
            DIM,
        );
        return;
    }
    let order = &view.order;
    let reveal = std::mem::take(&mut view.reveal);
    let mut list = pane(ui, "cue list", body, Layout::top_down(Align::Min));
    ScrollArea::vertical()
        .id_salt("cue rows")
        .auto_shrink(false)
        .show_viewport(&mut list, |ui, visible| {
            ui.set_height(ROW * order.len() as f32);
            let origin = ui.max_rect().min;
            // Leaves the scroll bar its own lane.
            let width = ui.max_rect().width() - 8.;
            let row = |n: usize| {
                Rect::from_min_size(origin + vec2(0., n as f32 * ROW), vec2(width, ROW - 2.))
            };
            if reveal && let Some(n) = order.iter().position(|&i| i == selected) {
                ui.scroll_to_rect(row(n), None)
            }
            let first = (visible.top() / ROW).max(0.) as usize;
            let last = ((visible.bottom() / ROW).ceil().max(0.) as usize).min(order.len());
            for (n, &i) in order.iter().enumerate().take(last).skip(first) {
                let on = picked.contains(&i);
                let (hit, a) = cue_row(ui, row(n), i, &cues[i], on, &view.meter);
                *act = a.or(*act);
                if hit.clicked() {
                    let at = crate::editor::selection::pick(
                        picked,
                        i,
                        Some(selected),
                        &hit,
                        |ids, from| {
                            let spot = |k| order.iter().position(|&o| o == k).unwrap_or(n);
                            let (a, b) = (spot(from), n);
                            ids.extend(&order[a.min(b)..=a.max(b)]);
                        },
                    );
                    if picked.is_empty() {
                        picked.insert(i);
                    }
                    if !matches!(act, Some(Act::Seek(_))) {
                        *act = Some(Act::Select(at.unwrap_or(i)));
                    }
                }
            }
        });
}

fn cue_row(
    ui: &mut Ui,
    r: Rect,
    index: usize,
    cue: &Cue,
    selected: bool,
    meter: &MeterMap,
) -> (Response, Option<Act>) {
    let col = accent(cue.lyric);
    let kind = if cue.lyric { "Lyric" } else { "Note" };
    let id = ui.id().with(("cue row", index));
    let hit = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let first = first_line(&cue.text);
    hit.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            format!(
                "{kind}, {}, {}",
                spoken(meter, cue.start),
                fit(first.unwrap_or("empty"), 240)
            ),
        )
    });
    // Above the row, so a single click on the time also moves the playhead.
    let place = place(meter, cue.start);
    let width = if place.len() > 7 { 76. } else { 54. };
    let slot = Rect::from_min_size(r.min + vec2(30., 0.), vec2(width, r.height()));
    let time = ui
        .interact(slot, id.with("time"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.label(format!("Go to {}", spoken(meter, cue.start)));
        });

    let p = ui.painter();
    if selected {
        p.rect_filled(r, 5., PANEL.lerp_to_gamma(col, 0.14));
    } else if hit.hovered() || time.hovered() {
        p.rect_filled(r, 5., PANEL.lerp_to_gamma(RAISED, 0.6));
    }
    if hit.has_focus() || time.has_focus() {
        p.rect_stroke(r, 5., Stroke::new(1.0_f32, col), StrokeKind::Inside);
    }
    let mark = if cue.lyric { Icon::Music } else { Icon::Pen };
    icon(p, r.left_center() + vec2(16., 0.), mark, col);
    centered_text(
        p,
        slot.center(),
        &place,
        bold(14.),
        if time.hovered() {
            col
        } else if selected {
            FG
        } else {
            DIM
        },
    );
    let (words, words_color) = match first {
        Some(s) => (fit(s, 240), FG),
        None if cue.lyric => ("Empty lyric", DIM),
        None => ("Empty note", DIM),
    };
    let x = slot.right() + 4.;
    let mut job =
        LayoutJob::simple_singleline(words.to_owned(), FontId::proportional(14.), words_color);
    job.wrap = TextWrapping::truncate_at_width((r.right() - 8. - x).max(0.));
    let galley = p.layout_job(job);
    let cap = p.layout_no_wrap("H".into(), FontId::proportional(14.), words_color);
    let mut origin = ink_origin(&galley, pos2(x, r.center().y), Align::Min);
    origin.y = r.center().y - cap.mesh_bounds.center().y;
    p.galley(origin, galley, words_color);

    let plain = ui.input(|i| !i.modifiers.any());
    let seek = plain && hit.double_clicked() || time.clicked();
    (hit, seek.then_some(Act::Seek(index)))
}

/// Note or lyric, as one control with two halves.
fn cue_kind(ui: &mut Ui, lyric: bool) -> Option<bool> {
    let (r, _) = ui.allocate_exact_size(vec2(108., 28.), Sense::hover());
    ui.painter().rect_filled(r, 6., BASE);
    let (a, b) = r.split_left_right_at_fraction(0.5);
    let mut choice = None;
    for (half, name, value) in [(a, "Note", false), (b, "Lyric", true)] {
        let half = half.shrink(2.);
        let on = value == lyric;
        let col = accent(value);
        let hit = ui
            .interact(half, ui.id().with(name), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), on, name)
        });
        let p = ui.painter();
        let mut face = half;
        if on && value {
            face = brand_key(p, &hit, half, 5.);
        } else if on {
            p.rect_filled(half, 5., PANEL.lerp_to_gamma(col, 0.2));
        }
        if hit.has_focus() {
            p.rect_stroke(half, 5., Stroke::new(1.0_f32, col), StrokeKind::Inside);
        }
        centered_text(
            p,
            face.center(),
            name,
            bold(13.),
            if on && value {
                BASE
            } else if on {
                col
            } else if hit.hovered() {
                FG
            } else {
                DIM
            },
        );
        if hit.clicked() && !on {
            choice = Some(value)
        }
    }
    choice
}

fn cue_editor(
    ui: &mut Ui,
    r: Rect,
    index: usize,
    cue: &Cue,
    view: &mut Workspace,
    act: &mut Option<Act>,
    ghost: &mut crate::studio::ghost::Ghost,
) -> Option<Cue> {
    let mut edited = None;
    let compact = cue.lyric && r.width() < 390.;
    let top = Rect::from_min_size(r.min, vec2(r.width(), HEAD));
    // Salted by cue: a half-typed position never carries over to another one.
    let mut head = pane(
        ui,
        ("cue fields", index),
        top,
        Layout::left_to_right(Align::Center),
    );
    if let Some(lyric) = cue_kind(&mut head, cue.lyric) {
        edited.get_or_insert_with(|| cue.clone()).lyric = lyric
    }
    if compact {
        head = pane(
            ui,
            ("lyric position", index),
            top.translate(vec2(0., 32.)),
            Layout::left_to_right(Align::Center),
        );
        head.spacing_mut().item_spacing.x = 3.;
    } else {
        head.add_space(6.);
    }
    let meter = &view.meter;
    let at = bar_beat(meter, cue.start);
    let (mut bar, mut beat) = at;
    let adjusting = head
        .scope(|ui| {
            ui.spacing_mut().interact_size = vec2(42., 28.);
            let hint = "Click to type, or drag sideways";
            label(ui, "Bar");
            let a = ui
                .add(number_key(
                    DragValue::new(&mut bar)
                        .range(1..=meter.bar_at(MAX_BEATS))
                        .speed(0.05)
                        .update_while_editing(false),
                ))
                .on_hover_text(hint);
            label(ui, "Beat");
            let b = ui
                .add(number_key(
                    DragValue::new(&mut beat)
                        .range(
                            1.0..=f64::from(meter.signature_at(meter.bar_start(bar)).numerator)
                                + 0.999,
                        )
                        .speed(0.02)
                        .max_decimals(3)
                        .update_while_editing(false),
                ))
                .on_hover_text(hint);
            a.has_focus() || a.dragged() || b.has_focus() || b.dragged()
        })
        .inner;
    if view.adjusting && !adjusting {
        // One more frame puts the moved cue in its new place in the list.
        ui.ctx().request_repaint()
    }
    view.adjusting = adjusting;
    if (bar, beat) != at {
        edited.get_or_insert_with(|| cue.clone()).start = start_at(meter, bar, beat)
    }
    if compact {
        head = pane(
            ui,
            ("line actions", index),
            Rect::from_min_max(top.min + vec2(112., 0.), top.max),
            Layout::left_to_right(Align::Center),
        );
    }
    if head
        .add(
            InkButton::new("Go to")
                .corner_radius(5.)
                .min_size(vec2(0., 28.)),
        )
        .on_hover_text("Move the playhead here")
        .clicked()
    {
        *act = Some(Act::Seek(index))
    }
    head.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .add(
                InkButton::new(RichText::new("Remove").color(DIM))
                    .frame_when_inactive(false)
                    .corner_radius(5.)
                    .min_size(vec2(0., 28.)),
            )
            .on_hover_text(shortcut!("Remove this cue. ", "Z", " brings it back."))
            .clicked()
        {
            *act = Some(Act::Remove(index))
        }
    });

    let body = Rect::from_min_max(
        pos2(
            r.left(),
            top.bottom() + GAP + if compact { 32. } else { 0. },
        ),
        r.max,
    );
    if !body.is_positive() {
        return edited;
    }
    ui.painter().rect_filled(body, 6., BASE);
    let id = ui.id().with("cue text");
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new("song text focus"), id));
    // Caret and typing history belong to one cue. Start fresh after a switch,
    // and after undo or Producer replaced the words underneath.
    if view.edited != Some(index) || view.text != cue.text {
        TextEdit::store_state(ui.ctx(), id, Default::default());
        if view.edited != Some(index) {
            view.unit = 0;
            view.split = 1;
        }
        view.edited = Some(index);
        view.text.clone_from(&cue.text)
    }
    let mut draft = Draft(Cow::Borrowed(&cue.text));
    let mut page = pane(ui, "cue page", body, Layout::top_down(Align::Min));
    let input = ScrollArea::vertical()
        .id_salt(("cue scroll", index))
        .auto_shrink(false)
        .show(&mut page, |ui| {
            // The margin is part of the field, so a click anywhere starts writing.
            TextEdit::multiline(&mut draft)
                .id(id)
                .frame(false)
                .margin(if cue.lyric {
                    Margin::symmetric(9, 6)
                } else {
                    Margin::symmetric(18, 14)
                })
                .font(FontId::proportional(17.))
                .text_color(FG)
                .hint_text(
                    RichText::new(if cue.lyric {
                        "Write a lyric…"
                    } else {
                        "Write a note…"
                    })
                    .color(DIM),
                )
                .desired_width(f32::INFINITY)
                .desired_rows(1)
                .min_size(vec2(0., body.height() - 1.))
                .show(ui)
        })
        .inner;
    if std::mem::take(&mut view.focus) {
        input.response.request_focus();
        ui.ctx().request_repaint()
    }
    let p = ui.painter();
    if cue.lyric
        && (ghost.holds_caret()
            || ghost.retain_lyric_focus(&input.response)
            || input.response.has_focus()
                && input
                    .cursor_range
                    .is_some_and(|r| r.is_empty() && r.primary.index == draft.0.chars().count()))
    {
        ghost.lyric(ui, body, index, &input, &draft.0);
    }
    if input.response.has_focus() {
        p.rect_stroke(
            body,
            6.,
            Stroke::new(1.0_f32, accent(cue.lyric).gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
    }
    let left = TEXT_LIMIT.saturating_sub(draft.0.len());
    if left < 200 {
        text(
            p,
            body.right_bottom() - vec2(14., 8.),
            Align2::RIGHT_BOTTOM,
            format!("{left} left"),
            12.,
            if left < 4 { accent(cue.lyric) } else { DIM },
        );
    }
    if let Cow::Owned(words) = draft.0
        && words != cue.text
    {
        view.text.clone_from(&words);
        edited.get_or_insert_with(|| cue.clone()).text = words
    }
    edited
}

#[cfg(test)]
mod tests;
