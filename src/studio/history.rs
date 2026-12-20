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
pub(super) fn show(ctx: &Context, history: &mut Timeline) {
    if !history.open {
        return;
    }
    let mut restore = None;
    studio_window(ctx, "History", &mut history.open, 420., |ui| {
        ui.add_space(8.);
        ui.label(title("Main", 14.).color(ACCENT));
        if history.rows.is_empty() {
            label(ui, "Edit or save this song to create a checkpoint.");
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(30));
        let height = (ctx.screen_rect().height() * 0.45).min(420.);
        ScrollArea::vertical()
            .id_salt("timeline")
            .max_height(height)
            .show_rows(ui, 53., history.rows.len(), |ui, range| {
                for i in range {
                    let (hash, cp) = &history.rows[i];
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 53.), Sense::hover());
                    let selected = history.selected.as_ref() == Some(hash);
                    let p = ui.painter().clone();
                    let background = p.add(Shape::Noop);
                    let x = rect.left() + 10.;
                    line(&p, pos2(x, rect.top()), pos2(x, rect.bottom()), BORDER);
                    p.circle_filled(
                        pos2(x, rect.center().y),
                        3.5,
                        if selected || i == 0 { ACCENT } else { DIM },
                    );
                    let author = match &cp.author {
                        Author::Musician => "You".to_owned(),
                        Author::Producer { title, .. } => format!("Producer · {title}"),
                    };
                    let mut row = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(22., 5.)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    row.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            label(ui, &relative(&cp.time));
                            ui.add(Label::new(title(author, 13.)).selectable(false).truncate());
                        });
                    });
                    row.add(
                        Label::new(RichText::new(&cp.summary).size(13.).color(DIM))
                            .selectable(false)
                            .truncate(),
                    );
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
                        if ui.add(InkButton::new("Copy summary")).clicked() {
                            ctx.copy_text(cp.summary.clone());
                            ui.close()
                        }
                    });
                }
            });
        ui.separator();
        if let Some((hash, cp)) = history
            .rows
            .iter()
            .find(|(h, _)| Some(h) == history.selected.as_ref())
        {
            ScrollArea::vertical()
                .id_salt("preview")
                .max_height(90.)
                .show(ui, |ui| {
                    ui.label(&cp.summary);
                });
            if ui.add(InkButton::new("Restore")).clicked() {
                restore = Some(hash.clone())
            }
        } else {
            label(ui, "Select to preview · Double-click to restore")
        }
    });
    if let Some(h) = restore {
        history.restore(h)
    }
}
