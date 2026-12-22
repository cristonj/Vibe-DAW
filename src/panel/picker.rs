//! Model selection and provider switching for the active thread.

use super::*;
use eframe::egui::text::{LayoutJob, TextWrapping};

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub(crate) fn model_name(id: &str) -> String {
    if let Some(id) = id.strip_prefix("claude-") {
        let mut parts = id.split('-');
        let name = capitalized(parts.next().unwrap_or_default());
        let mut label = format!("Claude {name}");
        let mut numeric = false;
        for part in parts {
            let digit = part.len() == 1 && part.as_bytes()[0].is_ascii_digit();
            label.push(if numeric && digit { '.' } else { ' ' });
            label.push_str(part);
            numeric = digit;
        }
        return label;
    }
    match id {
        "default" => return "Account default".into(),
        "fable" => return "Claude Fable · latest".into(),
        "sonnet" => return "Claude Sonnet · latest".into(),
        "opus" => return "Claude Opus · latest".into(),
        "haiku" => return "Claude Haiku · latest".into(),
        _ => {}
    }
    let mut words = id.split('-');
    let mut name = match words.next() {
        Some("gpt") => "GPT".to_owned(),
        Some("gemini") => "Gemini".to_owned(),
        _ => return id.to_owned(),
    };
    for word in words {
        name.push(
            if name == "GPT" && word.starts_with(|c: char| c.is_ascii_digit()) {
                '-'
            } else {
                ' '
            },
        );
        name.push_str(&capitalized(word));
    }
    name
}

pub(super) fn effort_name(id: &str) -> String {
    if id == "xhigh" {
        "Extra high".into()
    } else {
        capitalized(id)
    }
}

pub(super) fn model_button(ui: &mut Ui, a: &mut Producer, width: f32, capture: bool) {
    let connection = a.connection.as_ref();
    let name = match connection {
        Some(c) => model_name(&c.model),
        None if a.provider == Provider::OpenAI => "ChatGPT".into(),
        None if a.provider == Provider::Claude => "Claude".into(),
        None => "Google".into(),
    };
    let effort = connection.and_then(|c| c.effort.as_deref());
    let full = effort.map_or_else(|| name.clone(), |e| format!("{name} · {}", effort_name(e)));
    let inset = if connection.is_some() { 18. } else { 7. };
    let room = (width - inset - 23.).max(1.);
    let layout = |s| {
        let mut job = LayoutJob::simple_singleline(s, bold(12.5), FG);
        job.wrap = TextWrapping::truncate_at_width(room);
        ui.painter().layout_job(job)
    };
    let mut text = layout(full.clone());
    // At narrow widths prefer the model over a partial reasoning label.
    if text.elided && effort.is_some() {
        text = layout(name);
    }
    let size = vec2((inset + text.size().x + 23.).min(width), 30.);
    let (rect, hit) = ui.allocate_exact_size(size, Sense::click());
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            ui.is_enabled(),
            format!("Model · {full}"),
        )
    });
    let hit = hit
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{} · {full}", a.provider.title()));
    let id = Popup::default_response_id(&hit);
    let p = ui.painter();
    let face = quiet_face(p, rect, &hit, false);
    if connection.is_some() {
        p.circle_filled(face.left_center() + vec2(8., 0.), 3., MINT);
    }
    p.galley(
        ink_origin(&text, face.left_center() + vec2(inset, 0.), Align::Min),
        text,
        FG,
    );
    let end = face.right_center() - vec2(11., 0.);
    let d = if Popup::is_id_open(ui.ctx(), id) {
        -2.
    } else {
        2.
    };
    p.add(Shape::line(
        vec![end + vec2(-4., -d), end + vec2(0., d), end + vec2(4., -d)],
        Stroke::new(1.4_f32, if hit.hovered() { FG } else { DIM }),
    ));
    if capture {
        Popup::open_id(ui.ctx(), id);
    }
    Popup::menu(&hit)
        .align(RectAlign::TOP_END)
        .gap(5.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| picker(ui, a));
}

fn picker(ui: &mut Ui, a: &mut Producer) {
    ui.set_width(284.);
    ui.spacing_mut().item_spacing = vec2(4., 4.);
    ui.spacing_mut().button_padding = vec2(6., 4.);
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
        for (provider, name) in [
            (Provider::OpenAI, "OpenAI"),
            (Provider::Google, "Google"),
            (Provider::Claude, "Claude"),
        ] {
            let tab = InkButton::selectable(a.provider == provider, name).wrap();
            if ui.add_sized([w, 28.], tab).clicked() {
                a.change_provider(provider);
                if a.connection.is_none() {
                    ui.close();
                }
            }
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        label(
            ui,
            match a.provider {
                Provider::OpenAI => "Using your ChatGPT plan",
                Provider::Google => "Using your Google plan",
                Provider::Claude => "Claude Code · Listening disabled",
            },
        );
        if let Some(url) = a.provider.usage() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.hyperlink_to(RichText::new("Manage usage").size(12.), url);
            });
        }
    });
    let Some(c) = &mut a.connection else {
        ui.label(if a.checking_account() {
            "Checking your saved CLI session…"
        } else {
            "Sign in to see available models."
        });
        if ui.ink_button("Open Providers…").clicked() {
            a.providers_wanted = true;
            ui.close();
        }
        return;
    };
    let mut next = None;
    ScrollArea::vertical()
        .id_salt(("models", slot(a.provider)))
        .max_height(200.)
        .show(ui, |ui| {
            ui.spacing_mut().button_padding.x = 18.;
            for (id, audio) in &c.models {
                let selected = id == &c.model;
                let mut row = InkButton::selectable(selected, model_name(id)).wrap();
                if *audio {
                    row = row.right_text(RichText::new("Audio").size(12.).color(MINT));
                }
                let hit = ui.add(row).on_hover_text(id);
                if selected {
                    ui.painter()
                        .circle_filled(hit.rect.left_center() + vec2(9., 0.), 3., ACCENT);
                }
                if hit.clicked() {
                    next = Some(id.clone());
                }
            }
        });
    if let Some(id) = next {
        if id != c.model && c.select_model(&id) {
            a.audio = false;
        }
        if c.available_efforts().is_empty() {
            ui.close();
        }
    }
    if !c.available_efforts().is_empty() {
        ui.separator();
        label(ui, "Reasoning");
        let mut effort = c.effort.clone();
        ScrollArea::vertical()
            .id_salt(("effort", &c.model))
            .max_height(96.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .ink_selectable_value(&mut effort, None, "Default")
                        .clicked()
                    {
                        ui.close();
                    }
                    for id in c.available_efforts() {
                        if ui
                            .ink_selectable_value(&mut effort, Some(id.clone()), effort_name(id))
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
            });
        c.effort = effort;
    }
}
