//! Browse project snapshots and request a restore.

use super::*;
use crate::versions::{Author, Timeline};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn relative(stamp: &str) -> String {
    let Ok(t) = OffsetDateTime::parse(stamp, &Rfc3339) else {
        return stamp.into();
    };
    let elapsed = (OffsetDateTime::now_utc() - t).whole_seconds();
    match elapsed {
        ..60 => "just now".into(),
        60..3600 => format!("{}m ago", elapsed / 60),
        3600..86400 => format!("{}h ago", elapsed / 3600),
        _ => format!("{}d ago", elapsed / 86400),
    }
}
fn readable(label: &str) -> String {
    for (sign, verb) in [("+ ", "Added"), ("\u{2212} ", "Removed"), ("~ ", "Changed")] {
        if let Some(detail) = label.strip_prefix(sign) {
            return format!("{verb} {}", detail.trim());
        }
    }
    label.to_owned()
}
mod compare;
pub(super) fn show(ctx: &Context, studio: &mut Studio) {
    if studio.capture_target("history") {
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
    let width = (ctx.screen_rect().width() - 48.).clamp(260., 570.);
    studio_window(ctx, "History", &mut open, width, |ui| {
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            switcher(ui, history, project);
            ui.add(Label::new(title(&project.name, 13.).color(DIM)).truncate());
            if let Some(base) = studio.producer.thread_start(history)
                && ui.ink_button("Compare with thread start").clicked()
            {
                action = Some(("Compare with current", base));
            }
        });
        ui.horizontal(|ui| {
            if ui
                .ink_button("Export log")
                .on_hover_text("Save the full change log as JSON")
                .clicked()
                && let Some(path) = FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .set_file_name("history.json")
                    .save_file()
            {
                history.export_log(path);
            }
            ui.add(input_box(
                TextEdit::singleline(&mut history.query)
                    .hint_text(RichText::new("Search summaries or authors").color(DIM))
                    .desired_width(f32::INFINITY),
                true,
            ));
        });
        if history.rows.is_empty() {
            label(ui, "Edit or save this song to create a checkpoint.");
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(30));
        let query = history.query.trim().to_lowercase();
        let lanes = query.is_empty().then(|| lanes(history));
        let matches: Vec<_> = history
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, (_, cp))| {
                if query.is_empty() {
                    return Some(i);
                }
                let author = match &cp.author {
                    Author::Musician => "You".to_owned(),
                    Author::Producer { title, .. } => format!("Producer · {title}"),
                };

                (readable(&cp.summary).to_lowercase().contains(&query)
                    || author.to_lowercase().contains(&query))
                .then_some(i)
            })
            .collect();
        if matches.is_empty() {
            label(ui, "No matching checkpoints.");
            return;
        }
        let height =
            (ctx.screen_rect().height() - if width < 460. { 340. } else { 280. }).clamp(56., 420.);
        ScrollArea::vertical()
            .id_salt(("timeline", &query))
            .max_height(height)
            .show_rows(ui, 53., matches.len(), |ui, range| {
                for &i in &matches[range] {
                    let (hash, cp) = &history.rows[i];
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 53.), Sense::hover());
                    let selected = history.selected.as_ref() == Some(hash);
                    let p = ui.painter().clone();
                    let background = p.add(Shape::Noop);
                    if let Some(lanes) = &lanes {
                        let GraphRow {
                            lane,
                            links,
                            through,
                        } = &lanes[i];
                        for &column in through {
                            let x = rect.left() + 9. + column as f32 * 9.;
                            line(
                                &p,
                                pos2(x, rect.top() - 3.),
                                pos2(x, rect.bottom() + 3.),
                                lane_color(column),
                            );
                        }
                        let x = rect.left() + 9. + *lane as f32 * 9.;
                        for dest in links {
                            line(
                                &p,
                                pos2(x, rect.center().y),
                                pos2(rect.left() + 9. + *dest as f32 * 9., rect.bottom() + 3.),
                                lane_color(*dest),
                            );
                        }
                        line(
                            &p,
                            pos2(x, rect.top() - 3.),
                            pos2(x, rect.center().y),
                            lane_color(*lane),
                        );
                        p.circle_filled(
                            pos2(x, rect.center().y),
                            3.5,
                            if selected { ACCENT } else { lane_color(*lane) },
                        );
                    }
                    icon(
                        &p,
                        pos2(rect.left() + 50., rect.center().y),
                        match cp.author {
                            Author::Musician => Icon::Music,
                            Author::Producer { .. } => Icon::Brain,
                        },
                        DIM,
                    );
                    let author = match &cp.author {
                        Author::Musician => "You".to_owned(),
                        Author::Producer { title, .. } => format!("Producer · {title}"),
                    };
                    let mut row = ui.new_child(
                        UiBuilder::new()
                            .max_rect(Rect::from_min_max(
                                rect.min + vec2(65., 3.),
                                rect.max - vec2(10., 3.),
                            ))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    row.spacing_mut().item_spacing.y = 1.;
                    row.add(
                        Label::new(title(readable(&cp.summary), 13.))
                            .selectable(false)
                            .truncate(),
                    );
                    let names = history
                        .status
                        .branches
                        .iter()
                        .chain(&history.status.tags)
                        .filter(|(_, v)| *v == hash)
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    row.horizontal(|ui| {
                        label(ui, &relative(&cp.time));
                        if !names.is_empty() {
                            ui.add(
                                Label::new(RichText::new(names).size(12.).color(ACCENT)).truncate(),
                            );
                        }
                        ui.add(
                            Label::new(RichText::new(author).size(12.).color(DIM))
                                .selectable(false)
                                .truncate(),
                        );
                    });
                    let hit = ui.interact(rect, ui.id().with(hash), Sense::click());
                    if selected || hit.hovered() {
                        p.set(
                            background,
                            Shape::rect_filled(
                                rect,
                                4.,
                                ACCENT.gamma_multiply(if selected { 0.14 } else { 0.07 }),
                            ),
                        );
                    }
                    if hit.clicked() {
                        history.selected = Some(hash.clone())
                    }
                    if hit.double_clicked() {
                        restore = Some(hash.clone())
                    }
                    hit.context_menu(|ui| {
                        if ui.add(InkButton::new("Restore")).clicked() {
                            restore = Some(hash.clone());
                            ui.close()
                        }
                        for name in actions(cp.parents.is_empty()) {
                            if ui.add(InkButton::new(name)).clicked() {
                                action = Some((name, hash.clone()));
                                ui.close();
                            }
                        }
                        if ui.add(InkButton::new("Copy summary")).clicked() {
                            ctx.copy_text(cp.summary.clone());
                            ui.close()
                        }
                    });
                }
            });
        ui.separator();
        if let Some((hash, cp)) = matches
            .iter()
            .map(|&i| &history.rows[i])
            .find(|(h, _)| Some(h) == history.selected.as_ref())
        {
            ScrollArea::vertical()
                .id_salt("preview")
                .max_height(90.)
                .show(ui, |ui| {
                    ui.label(readable(&cp.summary));
                    label(ui, &cp.time);
                });
            ui.horizontal_wrapped(|ui| {
                if ui.add(InkButton::new("Restore")).clicked() {
                    restore = Some(hash.clone());
                }
                for name in actions(cp.parents.is_empty()) {
                    if ui.add(InkButton::new(name)).clicked() {
                        action = Some((name, hash.clone()));
                    }
                }
            });
        } else {
            label(ui, "Select to preview · Double-click to restore")
        }
    });
    history.open = open;
    if let Some((op, h)) = action {
        match op {
            "Compare with current" => {
                history.inspect(h, project, false);
                history.open = false
            }
            "Review edits" => {
                history.inspect(h, project, true);
                history.open = false
            }
            "Revert checkpoint" => history.apply("revert", h, project),
            _ => {
                history.prompt = Some((
                    if op == "Name this" { "tag" } else { "branch" }.into(),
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

fn actions(root: bool) -> impl Iterator<Item = &'static str> {
    [
        "Review edits",
        "Revert checkpoint",
        "Compare with current",
        "New version from here",
        "Name this",
    ]
    .into_iter()
    .skip(if root { 2 } else { 0 })
}
struct GraphRow {
    lane: usize,
    links: Vec<usize>,
    through: Vec<usize>,
}
fn lanes(h: &Timeline) -> Vec<GraphRow> {
    let mut paths = std::collections::BTreeMap::new();
    let mut active = std::collections::BTreeMap::new();
    for (i, hash) in h.status.branches.values().enumerate() {
        paths.insert(hash, i % 4);
    }
    h.rows
        .iter()
        .map(|(hash, cp)| {
            let lane = paths.get(hash).copied().unwrap_or_default();
            active.remove(hash);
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
                links,
                through,
            }
        })
        .collect()
}
fn switcher(ui: &mut Ui, h: &mut Timeline, p: &Project) {
    let current = h.status.current.clone();
    let button = ui.menu_button(
        format!("Version · {}", current.chars().take(20).collect::<String>()),
        |ui| {
            ui.set_width(224.);
            ui.spacing_mut().button_padding = vec2(10., 5.);
            for name in h.status.branches.keys().cloned().collect::<Vec<_>>() {
                ui.horizontal(|ui| {
                    let deletable = name != "Main" && name != current;
                    let width = ui.available_width() - if deletable { 68. } else { 0. };
                    let row = InkButton::selectable(name == current, &name)
                        .right_text(if name == current { "     " } else { "" })
                        .min_size(vec2(width, 28.))
                        .truncate();
                    let hit = ui.add_sized([width, 28.], row);
                    if name == current {
                        icon(
                            ui.painter(),
                            hit.rect.right_center() - vec2(17., 0.),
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
                    if deletable && ui.ink_small_button("Delete").clicked() {
                        h.change("delete".into(), name.clone(), String::new(), p);
                        ui.close();
                    }
                });
            }
            ui.separator();
            if ui.add(InkButton::new("New version")).clicked() {
                h.prompt = Some(("branch".into(), "HEAD".into(), String::new()));
                ui.close();
            }
            if current != "Main" {
                if ui.add(InkButton::new("Rename")).clicked() {
                    h.prompt = Some(("rename".into(), current.clone(), current.clone()));
                    ui.close();
                }
                if ui.add(InkButton::new("Combine into Main")).clicked() {
                    h.apply("combine", current.clone(), p);
                    ui.close();
                }
            }
            if !h.status.deleted.is_empty() {
                ui.menu_button("Recently deleted", |ui| {
                    for key in h.status.deleted.keys() {
                        let name = key.rsplit('/').next().unwrap_or_default();
                        if ui.ink_button(name).clicked() {
                            h.prompt = Some(("recover".into(), key.clone(), name.into()));
                            ui.close();
                        }
                    }
                });
            }
        },
    );
    if button.response.clicked() {
        h.refresh();
    }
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
        ui.text_edit_singleline(name);
        submit = ui
            .add_enabled(!name.trim().is_empty(), InkButton::new("Save"))
            .clicked();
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
    studio_window(ctx, "Review edits", &mut open, width, |ui| {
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
                    if ui.checkbox(&mut checked, readable(&c.label)).changed() {
                        if checked {
                            h.checked.insert(c.key.clone());
                        } else {
                            h.checked.remove(&c.key);
                        }
                    }
                }
            });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            label(
                ui,
                &format!("{} of {} selected", h.checked.len(), d.0.len()),
            );
            if ui
                .add_enabled(!h.checked.is_empty(), InkButton::new("Revert selected"))
                .clicked()
            {
                operation = Some("revert_selected");
            }
            if ui
                .add_enabled(
                    !h.checked.is_empty(),
                    InkButton::new("Take selected changes"),
                )
                .clicked()
            {
                operation = Some("take");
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
    use crate::versions::Checkpoint;
    let h = &mut s.history.versions;
    h.open = true;
    h.status.branches.insert("Main".into(), "4".into());
    h.status.branches.insert("Brighter hook".into(), "3".into());
    h.status.tags.insert("First mix".into(), "1".into());
    h.rows = [
        ("4", "Combined Brighter hook", vec!["2", "3"]),
        ("3", "Added a harmony in bars 5–8", vec!["1"]),
        ("2", "Moved Pocket to bar 3", vec!["1"]),
        ("1", "Recorded Velvet keys", vec![]),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, msg, parents))| {
        (
            id.into(),
            Checkpoint {
                parents: parents.into_iter().map(String::from).collect(),
                root: String::new(),
                author: if i == 1 {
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
                time: (OffsetDateTime::now_utc() - time::Duration::minutes(i as i64 * 4))
                    .format(&Rfc3339)
                    .unwrap(),
            },
        )
    })
    .collect();
    h.selected = Some("3".into());
}
