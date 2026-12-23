//! Browse project snapshots and request a restore.

use super::*;
use crate::versions::{Author, Checkpoint, Timeline};

fn readable(label: &str) -> String {
    for (sign, verb) in [("+ ", "Added"), ("\u{2212} ", "Removed"), ("~ ", "Changed")] {
        if let Some(detail) = label.strip_prefix(sign) {
            return format!("{verb} {}", detail.trim());
        }
    }
    label.to_owned()
}
/// Saves and restore points matter less at a glance than musical edits.
fn routine(summary: &str) -> bool {
    matches!(
        summary,
        "Saved project" | "Saved to cloud" | "Starting point"
    ) || summary.starts_with("Before ")
        || summary.starts_with("After ")
}
fn author(cp: &Checkpoint) -> String {
    match &cp.author {
        Author::Musician => "You".into(),
        Author::Producer { title, .. } if title.is_empty() => "Producer".into(),
        Author::Producer { title, .. } => format!("Producer · {title}"),
    }
}
/// Versions in lane order. The current one leads, so its line stays leftmost.
fn versions(h: &Timeline) -> impl Iterator<Item = (&String, &String)> {
    let current = &h.status.current;
    let branches = || h.status.branches.iter();
    branches()
        .filter(move |(name, _)| *name == current)
        .chain(branches().filter(move |(name, _)| *name != current))
}
/// Version and tag names on a checkpoint, with the color of their lane.
fn names<'a>(h: &'a Timeline, hash: &str) -> Vec<(&'a str, Color32)> {
    versions(h)
        .enumerate()
        .map(|(lane, (name, tip))| (name, tip, lane_color(lane)))
        .chain(h.status.tags.iter().map(|(name, tip)| (name, tip, DIM)))
        .filter(|(_, tip, _)| *tip == hash)
        .map(|(name, _, color)| (name.as_str(), color))
        .collect()
}
mod compare;

const ROW: f32 = 48.;
const COMPARE: &str = "Compare with current";
const REVIEW: &str = "Review edits";
const REVERT: &str = "Revert checkpoint";
const FORK: &str = "New version from here";
const NAME: &str = "Name this";

/// Opaque keycaps. Translucent dialog buttons look flat over a dark song.
fn raise(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = RAISED;
    w.hovered.weak_bg_fill = Color32::from_rgb(52, 55, 68);
    w.active.weak_bg_fill = Color32::from_rgb(62, 66, 82);
}
fn menu(
    ui: &mut Ui,
    key: InkButton,
    side: RectAlign,
    open: bool,
    content: impl FnOnce(&mut Ui),
) -> Response {
    let hit = ui.add(key.dropdown());
    if open {
        Popup::open_id(ui.ctx(), Popup::default_response_id(&hit));
    }
    Popup::menu(&hit)
        .align(side)
        .frame(glass_menu(ui))
        .show(content);
    hit
}
fn item(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let hit = ui.add(
        InkButton::new(name)
            .leading(icon, DIM)
            .right_text("")
            .min_size(vec2(ui.available_width(), 28.)),
    );
    if hit.clicked() {
        ui.close();
    }
    hit
}
/// The checkpoint commands shared by a row's context menu and the More menu.
fn commands(ui: &mut Ui, cp: &Checkpoint, all: bool) -> Option<&'static str> {
    ui.set_width(196.);
    let mut chosen = None;
    let root = cp.parents.is_empty();
    for (icon, name) in [
        (Icon::Tracks, COMPARE),
        (Icon::Sliders, REVIEW),
        (Icon::Branch, FORK),
        (Icon::Bookmark, NAME),
        (Icon::Undo, REVERT),
    ] {
        if !all && matches!(name, COMPARE | REVIEW) {
            continue;
        }
        let hit = ui
            .add_enabled_ui(!root || !matches!(name, REVIEW | REVERT), |ui| {
                item(ui, icon, name)
            })
            .inner
            .on_disabled_hover_text("Nothing comes before the first checkpoint");
        if hit.clicked() {
            chosen = Some(name);
        }
    }
    ui.separator();
    if item(ui, Icon::Copy, "Copy summary").clicked() {
        ui.ctx().copy_text(cp.summary.clone());
    }
    chosen
}

pub(super) fn show(ctx: &Context, studio: &mut Studio) {
    let shot = [
        "history",
        "history-versions",
        "history-export",
        "history-more",
    ]
    .into_iter()
    .find(|name| studio.capture_target(name));
    if shot.is_some() {
        capture(studio);
    }
    let project = &studio.project;
    let history = &mut studio.history.versions;
    prompt(ctx, history, project);
    parts(ctx, history, project);

    if !history.open {
        return;
    }
    let mut restore = None;
    let mut open = history.open;
    let mut action = None;
    let screen = ctx.screen_rect().size();
    let width = (screen.x - 48.).clamp(260., 620.);
    let narrow = width < 480.;
    studio_window(ctx, "History", &mut open, width, |ui| {
        raise(ui);
        ui.spacing_mut().item_spacing = vec2(8., 8.);
        ui.add_space(4.);
        let since = studio.producer.thread_start(history);
        ui.allocate_ui_with_layout(
            vec2(width, 32.),
            Layout::left_to_right(Align::Center),
            |ui| {
                switcher(ui, history, project, shot == Some("history-versions"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    export(ui, history, shot == Some("history-export"));
                    if !narrow
                        && let Some(base) = &since
                        && ui.add(thread_start()).clicked()
                    {
                        action = Some((COMPARE, base.clone()));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(&project.name).size(13.).color(DIM))
                                .selectable(false)
                                .truncate(),
                        );
                    });
                });
            },
        );
        if narrow
            && let Some(base) = &since
            && ui.add(thread_start()).clicked()
        {
            action = Some((COMPARE, base.clone()));
        }
        ui.horizontal(|ui| {
            let clear = if history.query.is_empty() { 0. } else { 64. };
            ui.add(input_box(
                TextEdit::singleline(&mut history.query)
                    .hint_text(RichText::new("Search edits, people or versions").color(DIM))
                    .desired_width(ui.available_width() - clear - 41.),
                true,
            ));
            if clear > 0.
                && ui
                    .add(InkButton::new("Clear").min_size(vec2(56., 32.)))
                    .clicked()
            {
                history.query.clear();
            }
        });
        if history.rows.is_empty() {
            blank(
                ui,
                "No checkpoints yet",
                "Edit or save this song to create one.",
            );
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(30));
        let query = history.query.trim().to_lowercase();
        let lanes = query.is_empty().then(|| lanes(history));
        let matches: Vec<_> = history
            .rows
            .iter()
            .enumerate()
            .filter(|(_, (hash, cp))| {
                let has = |s: &str| s.to_lowercase().contains(&query);
                query.is_empty()
                    || has(&readable(&cp.summary))
                    || has(&author(cp))
                    || has(&crate::clock::short(&cp.time))
                    || names(history, hash).iter().any(|(name, _)| has(name))
            })
            .map(|(i, _)| i)
            .collect();
        // The list takes the space left by the fixed header and details, so
        // selecting a row or typing a query never moves the window.
        let height = (screen.y - 344.).clamp(ROW * 1.5, ROW * 9.5);
        if matches.is_empty() {
            ui.allocate_ui(vec2(width, height), |ui| {
                ui.set_min_height(height);
                blank(
                    ui,
                    "No matching checkpoints",
                    "Try part of a track name or summary.",
                );
            });
        } else {
            let gutter = lanes.as_ref().map_or(10., |rows| {
                let widest = rows.iter().map(|r| r.lane).max().unwrap_or_default();
                26. + widest as f32 * 10.
            });
            ScrollArea::vertical()
                .id_salt(("timeline", &query))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.set_height(ROW * matches.len() as f32);
                    let top = ui.max_rect().min;
                    let seen = ui.clip_rect().y_range();
                    let first = ((seen.min - top.y) / ROW).max(0.) as usize;
                    for (n, &i) in matches.iter().enumerate().skip(first) {
                        let rect = Rect::from_min_size(
                            top + vec2(0., ROW * n as f32),
                            vec2(ui.available_width(), ROW),
                        );
                        if rect.top() > seen.max {
                            break;
                        }
                        let (hash, cp) = &history.rows[i];
                        let selected = history.selected.as_ref() == Some(hash);
                        let hit = ui.interact(rect, ui.id().with(hash), Sense::click());
                        if selected || hit.hovered() || hit.has_focus() {
                            ui.painter().rect_filled(
                                rect.shrink2(vec2(0., 1.)),
                                6.,
                                ACCENT.gamma_multiply(if selected { 0.13 } else { 0.06 }),
                            );
                        }
                        if let Some(lanes) = &lanes {
                            graph(ui.painter(), rect, &lanes[i], selected);
                        }
                        row(ui, rect.with_min_x(rect.left() + gutter), history, hash, cp);
                        if hit.clicked() {
                            history.selected = Some(hash.clone())
                        }
                        if hit.double_clicked() {
                            restore = Some(hash.clone())
                        }
                        hit.context_menu(|ui| {
                            if item(ui, Icon::History, "Restore").clicked() {
                                restore = Some(hash.clone());
                            }
                            if let Some(name) = commands(ui, cp, true) {
                                action = Some((name, hash.clone()));
                            }
                        });
                    }
                });
        }
        ui.separator();
        ui.allocate_ui(vec2(width, 90.), |ui| {
            ui.set_min_height(90.);
            let Some((hash, cp)) = matches
                .iter()
                .map(|&i| &history.rows[i])
                .find(|(h, _)| Some(h) == history.selected.as_ref())
            else {
                let count = matches.len();
                let noun = if count == 1 {
                    "checkpoint"
                } else {
                    "checkpoints"
                };
                blank(
                    ui,
                    &format!("{count} {noun}"),
                    "Select one to see what you can do with it. Double-click to restore.",
                );
                return;
            };
            let summary = readable(&cp.summary);
            ui.spacing_mut().item_spacing.y = 4.;
            ui.add(Label::new(title(&summary, 15.)).truncate())
                .on_hover_text(&summary);
            let mut facts = vec![crate::clock::full(&cp.time), author(cp)];
            facts.extend(
                names(history, hash)
                    .into_iter()
                    .map(|(name, _)| name.to_owned()),
            );
            ui.add(Label::new(RichText::new(facts.join("  ·  ")).size(12.).color(DIM)).truncate());
            ui.add_space(6.);
            ui.horizontal(|ui| {
                let key = |name: &str| InkButton::new(name).min_size(vec2(0., 32.));
                if ui
                    .add(key("Restore").leading(Icon::History, FG))
                    .on_hover_text("Return to this checkpoint. Later work stays in History.")
                    .clicked()
                {
                    restore = Some(hash.clone());
                }
                if !narrow {
                    if ui
                        .add(key(COMPARE))
                        .on_hover_text("Outline the differences and listen to both")
                        .clicked()
                    {
                        action = Some((COMPARE, hash.clone()));
                    }
                    if ui
                        .add_enabled(!cp.parents.is_empty(), key(REVIEW))
                        .on_hover_text("Choose individual edits to undo or apply")
                        .on_disabled_hover_text("Nothing comes before the first checkpoint")
                        .clicked()
                    {
                        action = Some((REVIEW, hash.clone()));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    menu(
                        ui,
                        key("More"),
                        RectAlign::TOP_END,
                        shot == Some("history-more"),
                        |ui| {
                            if let Some(name) = commands(ui, cp, narrow) {
                                action = Some((name, hash.clone()));
                            }
                        },
                    );
                });
            });
        });
    });
    history.open = open;
    if let Some((op, h)) = action {
        match op {
            COMPARE => {
                history.inspect(h, project, false);
                history.open = false
            }
            REVIEW => {
                history.inspect(h, project, true);
                history.open = false
            }
            REVERT => history.apply("revert", h, project),
            _ => {
                history.prompt = Some((
                    if op == NAME { "tag" } else { "branch" }.into(),
                    h,
                    String::new(),
                ))
            }
        }
    }
    if let Some(h) = restore {
        history.restore(h)
    }
}

fn thread_start() -> InkButton {
    InkButton::new("Compare with thread start").min_size(vec2(0., 32.))
}
fn blank(ui: &mut Ui, heading: &str, detail: &str) {
    ui.spacing_mut().item_spacing.y = 4.;
    ui.add_space(6.);
    ui.label(title(heading, 14.));
    label(ui, detail);
}
fn export(ui: &mut Ui, h: &mut Timeline, open: bool) {
    let key = InkButton::new("Export").min_size(vec2(0., 32.));
    menu(ui, key, RectAlign::BOTTOM_END, open, |ui| {
        ui.set_width(168.);
        if item(ui, Icon::Folder, "Save to Git…")
            .on_hover_text(
                "Save this song and its history in a local vibeprojects repository, \
                 including recordings, version names and checkpoint details. \
                 Vibe never uploads it.",
            )
            .clicked()
        {
            let dialog = Dialog::folder()
                .title("Save song, recordings and history to a local vibeprojects folder");
            picker::ask(ui.ctx(), dialog, |s, folder| {
                for folder in folder {
                    s.history.versions.save_to_git(folder, &s.project);
                }
                Ok(())
            });
        }
        if item(ui, Icon::Branch, "GitHub…").clicked() {
            h.github_open = true;
        }
        if item(ui, Icon::File, "Export log…")
            .on_hover_text("Save the full change log as JSON")
            .clicked()
        {
            let dialog = Dialog::save("history.json").filter("JSON", &["json"]);
            picker::ask(ui.ctx(), dialog, |s, path| {
                for path in path {
                    s.history.versions.export_log(path);
                }
                Ok(())
            });
        }
    });
}
/// Summary and author on the left, time and version names on the right.
fn row(ui: &Ui, rect: Rect, h: &Timeline, hash: &str, cp: &Checkpoint) {
    let p = ui.painter();
    let right = rect.right() - 12.;
    let (upper, lower) = (rect.top() + 16., rect.top() + 34.);
    let put = |text: String, font: FontId, color: Color32, room: f32| {
        let mut job = text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = text::TextWrapping::truncate_at_width(room.max(0.));
        p.layout_job(job)
    };
    let small = FontId::proportional(12.);
    let time = put(
        crate::clock::short(&cp.time),
        small.clone(),
        DIM,
        rect.width(),
    );
    let edge = right - time.size().x;
    p.galley(pos2(edge, upper - time.size().y * 0.5), time, DIM);
    let quiet = routine(&cp.summary);
    let summary = put(
        readable(&cp.summary),
        if quiet {
            FontId::proportional(13.)
        } else {
            bold(13.)
        },
        if quiet { DIM } else { FG },
        edge - rect.left() - 16.,
    );
    p.galley(
        pos2(rect.left(), upper - summary.size().y * 0.5),
        summary,
        FG,
    );

    let mut edge = right;
    for (name, color) in names(h, hash) {
        let ink = put(name.to_owned(), small.clone(), color, 150.);
        let pill = Rect::from_min_max(
            pos2(edge - ink.size().x - 14., lower - 9.),
            pos2(edge, lower + 9.),
        );
        if pill.left() < rect.left() + 90. {
            break;
        }
        p.rect_filled(pill, 5., color.gamma_multiply(0.13));
        if color != DIM && name == h.status.current {
            p.rect_stroke(
                pill,
                5.,
                Stroke::new(1_f32, color.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
        }
        p.galley(pill.center() - ink.size() * 0.5, ink, color);
        edge = pill.left() - 6.;
    }
    let by = put(author(cp), small, DIM, edge - rect.left() - 10.);
    p.galley(pos2(rect.left(), lower - by.size().y * 0.5), by, DIM);
}
fn graph(p: &Painter, rect: Rect, row: &GraphRow, selected: bool) {
    let x = |lane: usize| rect.left() + 12. + lane as f32 * 10.;
    let y = rect.center().y;
    for &lane in &row.through {
        line(
            p,
            pos2(x(lane), rect.top()),
            pos2(x(lane), rect.bottom()),
            lane_color(lane),
        );
    }
    for &dest in &row.links {
        line(
            p,
            pos2(x(row.lane), y),
            pos2(x(dest), rect.bottom()),
            lane_color(dest),
        );
    }
    let color = lane_color(row.lane);
    if row.child {
        line(
            p,
            pos2(x(row.lane), rect.top()),
            pos2(x(row.lane), y),
            color,
        );
    }
    let dot = pos2(x(row.lane), y);
    if selected {
        p.circle_filled(dot, 6., ACCENT);
    }
    p.circle_filled(dot, 4., color);
}

struct GraphRow {
    lane: usize,
    /// A newer checkpoint in the list descends from this one.
    child: bool,
    links: Vec<usize>,
    through: Vec<usize>,
}
fn lanes(h: &Timeline) -> Vec<GraphRow> {
    let mut paths = std::collections::BTreeMap::new();
    let mut active = std::collections::BTreeMap::new();
    let parents: std::collections::HashMap<_, _> = h
        .rows
        .iter()
        .map(|(hash, cp)| (hash, &cp.parents))
        .collect();
    // Each version claims its own line of edits. Shared history stays with the first.
    for (i, (_, tip)) in versions(h).enumerate() {
        let mut next = Some(tip);
        while let Some(hash) = next.filter(|hash| !paths.contains_key(hash)) {
            paths.insert(hash, i % 4);
            next = parents.get(hash).and_then(|p| p.first());
        }
    }
    h.rows
        .iter()
        .map(|(hash, cp)| {
            let lane = paths.get(hash).copied().unwrap_or_default();
            let child = active.remove(hash).is_some();
            let through = active.values().copied().collect();
            let links = cp
                .parents
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let dest = *paths.entry(p).or_insert((lane + i) % 4);
                    active.insert(p, dest);
                    dest
                })
                .collect();
            GraphRow {
                lane,
                child,
                links,
                through,
            }
        })
        .collect()
}
fn switcher(ui: &mut Ui, h: &mut Timeline, p: &Project, open: bool) {
    let current = h.status.current.clone();
    let short: String = current.chars().take(20).collect();
    let key = InkButton::new(format!("Version · {short}"))
        .leading(Icon::Branch, lane_color(0))
        .min_size(vec2(0., 32.));
    let hit = menu(ui, key, RectAlign::BOTTOM_START, open, |ui| {
        ui.set_width(248.);
        for name in h.status.branches.keys().cloned().collect::<Vec<_>>() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let deletable = name != "Main" && name != current;
                let size = vec2(ui.available_width() - 34., 30.);
                let hit = ui.add_sized(
                    size,
                    InkButton::selectable(name == current, &name)
                        .right_text("")
                        .min_size(size)
                        .truncate(),
                );
                if name == current {
                    icon(
                        ui.painter(),
                        hit.rect.right_center() + vec2(19., 0.),
                        Icon::Check,
                        MINT,
                    );
                }
                if hit.on_hover_text(&name).clicked() {
                    if name != current {
                        h.apply("switch", name.clone(), p);
                    }
                    ui.close();
                }
                ui.add_space(4.);
                if deletable && tool(ui, Icon::Trash, "Delete version").clicked() {
                    h.change("delete".into(), name.clone(), String::new(), p);
                    ui.close();
                }
            });
        }
        ui.separator();
        if item(ui, Icon::Plus, "New version").clicked() {
            h.prompt = Some(("branch".into(), "HEAD".into(), String::new()));
        }
        if current != "Main" {
            if item(ui, Icon::Pen, "Rename").clicked() {
                h.prompt = Some(("rename".into(), current.clone(), current.clone()));
            }
            if item(ui, Icon::Branch, "Combine into Main").clicked() {
                h.apply("combine", current.clone(), p);
            }
        }
        if !h.status.deleted.is_empty() {
            ui.ink_menu_button("Recently deleted", |ui| {
                for key in h.status.deleted.keys() {
                    let name = key.rsplit('/').next().unwrap_or_default();
                    if ui.ink_button(name).clicked() {
                        h.prompt = Some(("recover".into(), key.clone(), name.into()));
                        ui.close();
                    }
                }
            });
        }
    });
    if hit.clicked() {
        h.refresh();
    }
    hit.on_hover_text(format!("{current}: switch, create or combine versions"));
}
fn prompt(ctx: &Context, h: &mut Timeline, p: &Project) {
    let Some((op, _from, name)) = &mut h.prompt else {
        return;
    };
    let mut open = true;
    let mut submit = false;
    let heading = match op.as_str() {
        "tag" => "Name this checkpoint",
        "recover" => "Recover version",
        "rename" => "Rename version",
        _ => "New version",
    };
    studio_window(ctx, heading, &mut open, 320., |ui| {
        raise(ui);
        ui.spacing_mut().item_spacing.y = 10.;
        ui.add_space(4.);
        let ready = !name.trim().is_empty();
        let field = ui.add(input_box(
            TextEdit::singleline(name)
                .hint_text(RichText::new("Name").color(DIM))
                .char_limit(128)
                .desired_width(302.),
            false,
        ));
        if ui.memory(|m| m.focused().is_none()) && !field.lost_focus() {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = InkButton::new("Save").min_size(vec2(72., 32.));
            submit = ui.add_enabled(ready, save).clicked() || ready && enter;
        });
    });
    if submit {
        let (op, from, name) = h.prompt.take().unwrap();
        h.change(op, name, from, p);
    } else if !open {
        h.prompt = None;
    }
}
fn parts(ctx: &Context, h: &mut Timeline, p: &Project) {
    let Some((hash, d)) = &h.parts else { return };
    let mut open = true;
    let mut operation = None;
    let width = (ctx.screen_rect().width() - 48.).clamp(260., 540.);
    studio_window(ctx, REVIEW, &mut open, width, |ui| {
        raise(ui);
        if let Some((_, cp)) = h.rows.iter().find(|(id, _)| id == hash) {
            ui.label(title(readable(&cp.summary), 14.));
        }
        if d.is_empty() {
            label(ui, "This checkpoint has no edits.");
            return;
        }
        label(
            ui,
            "Revert undoes the checked edits. Take applies them to your current version.",
        );
        ui.separator();
        ScrollArea::vertical()
            .id_salt(hash)
            .max_height(ctx.screen_rect().height() * 0.48)
            .show(ui, |ui| {
                for c in &d.0 {
                    let mut checked = h.checked.contains(&c.key);
                    if tick(ui, &mut checked, readable(&c.label)).changed() {
                        if checked {
                            h.checked.insert(c.key.clone());
                        } else {
                            h.checked.remove(&c.key);
                        }
                    }
                }
            });
        ui.separator();
        label(
            ui,
            &format!("{} of {} selected", h.checked.len(), d.0.len()),
        );
        ui.horizontal_wrapped(|ui| {
            let any = !h.checked.is_empty();
            for (op, name) in [
                ("revert_selected", "Revert selected"),
                ("take", "Take selected changes"),
            ] {
                let key = InkButton::new(name).min_size(vec2(0., 32.));
                if ui.add_enabled(any, key).clicked() {
                    operation = Some(op);
                }
            }
        });
    });
    if let Some(op) = operation {
        h.apply(op, hash.clone(), p);
        open = false;
    }
    if !open {
        h.open = operation.is_none();
        h.parts = None;
    }
}
fn lane_color(i: usize) -> Color32 {
    [
        Color32::from_rgb(135, 209, 186),
        AMBER,
        Color32::from_rgb(134, 194, 230),
        DIM,
    ][i % 4]
}
// Like the other capture fixtures, keep this entirely separate from real histories.
fn capture(s: &mut Studio) {
    use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
    let h = &mut s.history.versions;
    h.open = true;
    // `VIBE_HISTORY` shows a log saved with `mvc log --json`.
    if let Some(path) = std::env::var_os("VIBE_HISTORY") {
        let log = std::fs::read(path).expect("history log");
        let mut log: serde_json::Value = serde_json::from_slice(&log).expect("history log");
        h.rows.clear();
        for cp in log["checkpoints"].as_array_mut().into_iter().flatten() {
            let id = cp["id"].as_str().unwrap_or_default().to_owned();
            for name in cp["names"].as_array().into_iter().flatten() {
                let name = name.as_str().unwrap_or_default();
                h.status.branches.insert(name.into(), id.clone());
            }
            let cp = serde_json::from_value(cp.take()).expect("checkpoint");
            h.rows.push((id, cp));
        }
        h.selected = h.rows.first().map(|(id, _)| id.clone());
        return;
    }
    h.status.branches.insert("Main".into(), "9".into());
    h.status.branches.insert("Brighter hook".into(), "7".into());
    h.status.tags.insert("First mix".into(), "4".into());
    h.rows = [
        ("9", "Saved project", vec!["8"]),
        ("8", "Combined Brighter hook", vec!["6", "7"]),
        ("7", "Added a harmony in bars 5–8", vec!["5"]),
        ("6", "Moved Pocket to bar 3", vec!["5"]),
        ("5", "Edited Velvet keys · Fm7, 6 notes", vec!["4"]),
        ("4", "Saved project", vec!["3"]),
        ("3", "Changed Tape bass level to −7.5 dB", vec!["2"]),
        ("2", "Recorded Velvet keys", vec!["1"]),
        ("1", "Starting point", vec![]),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, msg, parents))| {
        (
            id.into(),
            Checkpoint {
                parents: parents.into_iter().map(String::from).collect(),
                root: String::new(),
                author: if i == 2 {
                    Author::Producer {
                        title: "Chorus".into(),
                        thread: String::new(),
                        turn: String::new(),
                        model: String::new(),
                    }
                } else {
                    Author::Musician
                },
                summary: msg.into(),
                time: (OffsetDateTime::now_utc() - Duration::minutes(i as i64 * 4))
                    .format(&Rfc3339)
                    .unwrap(),
            },
        )
    })
    .collect();
    h.selected = Some("7".into());
}
