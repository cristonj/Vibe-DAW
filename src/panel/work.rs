use super::*;
use crate::producer::actions::Action;
use crate::providers::work::Row;
use eframe::egui;
use serde_json::{Value, json};
fn details(v: &Value) -> String {
    match v {
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| format!("{}  {}", k.replace('_', " "), details(v)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Array(a) => {
            a.iter()
                .map(details)
                .collect::<Vec<_>>()
                .join(if a.iter().any(Value::is_object) {
                    "\n\n"
                } else {
                    "  "
                })
        }
        Value::String(s) => s.clone(),
        Value::Null => "—".into(),
        _ => v.to_string(),
    }
}
// CollapsingHeader forces Extend on plain text. Pre-layout inside the disclosure gutter.
fn header(ui: &Ui, title: String, ink: Color32) -> CollapsingHeader {
    let width = ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x;
    let text = WidgetText::from(RichText::new(title).size(12.).color(ink));
    CollapsingHeader::new(text.into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        width.max(1.),
        TextStyle::Button,
    ))
    .icon(|_, _, _| {})
}

pub(super) fn show(
    ui: &mut Ui,
    rows: &[Row],
    commands: &mut Vec<Action>,
    live: Option<&str>,
    open: bool,
    extra: impl FnOnce(&mut Ui),
) {
    if rows.is_empty() && live.is_none() {
        extra(ui);
        return;
    }
    let edits = rows.iter().filter(|r| r.args.get("op").is_some()).count();
    let count = rows.iter().filter(|r| !r.text).count();
    let summary = format!(
        "{count} step{} · {edits} edit{}",
        if count == 1 { "" } else { "s" },
        if edits == 1 { "" } else { "s" }
    );
    let label = live.map(str::to_owned).unwrap_or_else(|| {
        if count > 0 {
            summary.clone()
        } else {
            "Work log".into()
        }
    });
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("work-log", live.is_some(), open)),
        open,
    );
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::click());
    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    if hit.clicked() {
        state.toggle(ui);
    }
    let lit = hit.hovered() || hit.has_focus();
    let ink = if lit { FG } else { DIM };
    let center = r.left_center() + vec2(10., 0.);
    let stage = live.unwrap_or_default().to_lowercase();
    let glyph = if live.is_none() {
        Icon::History
    } else if stage.contains("think") {
        Icon::Brain
    } else if stage.contains("listen") {
        Icon::Music
    } else if stage.contains("check") {
        Icon::Check
    } else {
        Icon::Sliders
    };
    let p = ui.painter();
    icon(p, center, glyph, ink);
    let mut job = egui::text::LayoutJob::simple_singleline(label, FontId::proportional(13.), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 66.).max(1.));
    let g = p.layout_job(job);
    let x = r.left() + 26.;
    let end = x + g.size().x;
    p.galley(ink_origin(&g, pos2(x, center.y), Align::Min), g, ink);
    let dots = end + 10.;
    if live.is_some() {
        let motion = ui.style().animation_time > 0.;
        let time = ui.input(|i| i.time) as f32;
        // Provider polling already drives repaints. Never animate a finished turn.
        for i in 0..3 {
            let phase = if motion {
                (time * 5. - i as f32 * 0.9).sin().max(0.)
            } else {
                0.
            };
            p.circle_filled(
                pos2(dots + 5. * i as f32, center.y - 2. * phase),
                1.55,
                ink.gamma_multiply(0.55 + 0.45 * phase),
            );
        }
    }
    if lit {
        // Points the way it will open, clear of the dots.
        let c = pos2(end + if live.is_some() { 33. } else { 12. }, center.y);
        let points = if state.is_open() {
            [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
        } else {
            [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
        };
        p.line(points.map(|v| c + v).to_vec(), Stroke::new(1.5_f32, DIM));
    }
    if live.is_some() && !state.is_open() {
        recent(ui, rows);
    }
    state.show_body_unindented(ui, |ui| {
        if live.is_some() && count > 0 {
            ui.small(summary);
        }
        ui.spacing_mut().item_spacing.y = 2.;
        ui.spacing_mut().interact_size.y = 20.;
        let mut start = 0;
        for batch in rows.chunk_by(|a, b| kind(a).is_some() && kind(a) == kind(b)) {
            let mut render = |ui: &mut Ui| {
                for (offset, row) in batch.iter().enumerate() {
                    step(ui, start + offset, row, commands);
                }
            };
            if batch.len() >= 3 {
                let title = format!("{} {}", batch.len(), kind(&batch[0]).unwrap());
                let ink = if batch.iter().any(|r| r.failed) {
                    AMBER
                } else {
                    DIM
                };
                header(ui, title, ink)
                    .id_salt(("batch", start))
                    .show(ui, render);
            } else {
                render(ui);
            }
            start += batch.len();
        }
        extra(ui);
    });
}

/// The newest finished steps, so watching needs no clicking.
fn recent(ui: &mut Ui, rows: &[Row]) {
    let done: Vec<_> = rows
        .iter()
        .filter(|r| !r.text && r.started.is_none())
        .collect();
    ui.spacing_mut().item_spacing.y = 1.;
    for row in &done[done.len().saturating_sub(3)..] {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
        let p = ui.painter();
        let (glyph, ink) = if row.failed {
            (Icon::Close, AMBER)
        } else {
            (Icon::Check, DIM)
        };
        icon(p, r.left_center() + vec2(10., 0.), glyph, ink);
        let mut job = egui::text::LayoutJob::simple_singleline(
            row.label.clone(),
            FontId::proportional(12.5),
            DIM,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 30.).max(1.));
        let g = p.layout_job(job);
        p.galley(
            ink_origin(&g, r.left_center() + vec2(26., 0.), Align::Min),
            g,
            DIM,
        );
    }
}

// Keep the original order so a check or a message always separates edit batches.
fn kind(row: &Row) -> Option<&'static str> {
    if row.args.get("op").is_some() {
        Some("edits")
    } else if row.args.get("get").is_some() {
        Some("inspections")
    } else {
        None
    }
}

fn step(ui: &mut Ui, i: usize, r: &Row, commands: &mut Vec<Action>) {
    if r.text {
        ui.add(markdown::reply(&r.label));
        return;
    }
    let (icon, color) = if r.failed {
        ("!  ", AMBER)
    } else if r.started.is_some() {
        ("…  ", ACCENT)
    } else {
        ("", DIM)
    };
    let ms = r.started.map_or(r.ms, |s| s.elapsed().as_millis() as u64);
    let title = format!("{icon}{}  ·  {:.1}s", r.label, ms as f64 / 1000.);
    header(ui, title, color).id_salt(i).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Copy details").clicked() {
                ui.ctx()
                    .copy_text(json!({"request":r.args,"result":r.result}).to_string());
            }
            if let Some(track) = r.args["track"].as_u64()
                && ui.small_button("Go to track").clicked()
            {
                commands.push(Action::Select {
                    track: track as usize,
                    clip: r.args["clip"].as_u64().map(|i| i as usize),
                })
            }
            if let Some(beat) = ["beat", "start", "from"]
                .iter()
                .find_map(|k| r.args[k].as_f64())
                && r.args["get"] != "notes"
                && ui.small_button("Go to beat").clicked()
            {
                commands.push(Action::Seek { beat: beat as f32 })
            }
        });
        ScrollArea::vertical()
            .max_height(145.)
            .id_salt(("details", i))
            .show(ui, |ui| {
                for (name, v) in [("Request", &r.args), ("Result", &r.result)] {
                    if !v.is_null() {
                        ui.strong(name);
                        ui.add(egui::Label::new(RichText::new(details(v)).size(12.)).wrap());
                    }
                }
            });
    });
}
pub(super) fn demo() -> Vec<Row> {
    let mut rows = vec![];
    for (label, args, result) in [
        (
            "Measured levels · bars 1–4",
            json!({"get":"levels","from":0,"to":16}),
            json!({"peak_dbfs":-3.6,"lufs":-16.2}),
        ),
        (
            "Adjusted bass · bar 1",
            json!({"op":"mix","track":1,"volume_db":-6}),
            json!({"before":-4,"after":-6}),
        ),
        (
            "Listening to bars 5–8",
            json!({"get":"listen","from":16,"to":32}),
            Value::Null,
        ),
    ] {
        rows.push(Row {
            label: label.into(),
            args,
            result,
            ms: 840,
            ..Default::default()
        })
    }
    rows[2].started = Some(Instant::now());
    rows
}

#[cfg(test)]
#[test]
fn long_steps_stay_inside_a_narrow_chat() {
    let ctx = Context::default();
    install_fonts(&ctx);
    let mut rows = demo();
    rows[0].label = format!("Window Rhodes · Minor ninths · {}", "sample".repeat(40));
    for open in [false, true] {
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(242.);
                let bounds = ui.available_rect_before_wrap();
                show(ui, &rows, &mut Vec::new(), None, open, |_| {});
                assert!(ui.min_rect().right() <= bounds.right() + 1.);
                assert_eq!(ui.cursor().top() - bounds.top() > 60., open);
            });
        });
    }
}
