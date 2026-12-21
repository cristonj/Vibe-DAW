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
pub(super) fn show(
    ui: &mut Ui,
    rows: &[Row],
    commands: &mut Vec<Action>,
    elapsed: Option<u64>,
    open: bool,
) {
    if rows.is_empty() {
        return;
    }
    let edits = rows.iter().filter(|r| r.args.get("op").is_some()).count();
    let count = rows.iter().filter(|r| !r.text).count();
    let edits = format!("{edits} edit{}", if edits == 1 { "" } else { "s" });
    let count = format!("{count} step{}", if count == 1 { "" } else { "s" });
    let label = if let Some(s) = elapsed {
        format!("Worked {}m {:02}s · {count} · {edits}", s / 60, s % 60)
    } else {
        format!("Working · {count} · {edits}")
    };
    egui::CollapsingHeader::new(RichText::new(label).size(12.).color(DIM))
        .id_salt(("work", elapsed.is_some()))
        .default_open(open)
        .show_unindented(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.spacing_mut().interact_size.y = 20.;
            for (i, r) in rows.iter().enumerate() {
                if r.text {
                    ui.label(RichText::new(&r.label).size(13.));
                    continue;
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
                egui::CollapsingHeader::new(RichText::new(title).size(12.).color(color))
                    .id_salt(i)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button("Copy details").clicked() {
                                ui.ctx().copy_text(
                                    json!({"request":r.args,"result":r.result}).to_string(),
                                );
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
                                        ui.add(
                                            egui::Label::new(RichText::new(details(v)).size(12.))
                                                .wrap(),
                                        );
                                    }
                                }
                            });
                    });
            }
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
