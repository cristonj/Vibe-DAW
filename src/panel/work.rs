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
    let mut label = live.unwrap_or("Work log").to_owned();
    if count > 0 {
        label.push_str(&format!(
            " · {count} step{}",
            if count == 1 { "" } else { "s" }
        ));
    }
    if edits > 0 {
        label.push_str(&format!(
            " · {edits} edit{}",
            if edits == 1 { "" } else { "s" }
        ));
    }
    header(
        ui,
        label,
        if rows.iter().any(|r| r.failed) {
            PINK
        } else {
            DIM
        },
    )
    .id_salt(("work-log", live.is_some(), open))
    .default_open(open)
    .show_unindented(ui, |ui| {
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
                    PINK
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
        ("!  ", PINK)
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
