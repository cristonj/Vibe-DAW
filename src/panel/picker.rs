//! One menu with every connected provider's models, for the thread in front.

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

/// How much of a provider's tightest limit is used: its name, 0–1 and when it starts over.
#[derive(Clone, Default)]
pub(crate) struct PlanLeft {
    pub name: String,
    pub used: f32,
    pub resets: Option<i64>,
}
pub(crate) type Plans = [Option<PlanLeft>; 3];

fn ink_for(used: f32) -> Color32 {
    match used {
        u if u >= 0.9 => PINK,
        u if u >= 0.75 => AMBER,
        _ => DIM,
    }
}

pub(super) fn model_button(
    ui: &mut Ui,
    a: &mut Producer,
    plans: &Plans,
    width: f32,
    capture: bool,
) {
    let connection = a.connection.as_ref();
    let name = match (connection, &a.restored_model) {
        (Some(c), _) => model_name(&c.model),
        (None, Some((model, _))) => model_name(model),
        _ => "Choose a model".into(),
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
    // "Choose a…" would drop the one word that matters.
    if text.elided && connection.is_none() && a.restored_model.is_none() {
        text = layout("Model".into());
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
    let plan = plans[slot(a.provider)].as_ref();
    let mut hint = format!("{} · {full}", a.provider.title());
    if let Some(p) = plan {
        hint.push_str(&format!("\n{} {:.0}% used", p.name, p.used * 100.));
    }
    let hit = hit
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint);
    let id = Popup::default_response_id(&hit);
    let p = ui.painter();
    let face = quiet_face(p, rect, &hit, false);
    if connection.is_some() {
        let ink = match plan.map(|p| p.used) {
            Some(used) if used >= 0.75 => ink_for(used),
            _ => MINT,
        };
        p.circle_filled(face.left_center() + vec2(8., 0.), 3., ink);
    }
    p.galley(
        ink_origin(&text, face.left_center() + vec2(inset, 0.), Align::Min),
        text,
        FG,
    );
    let end = face.right_center() - vec2(11., 0.);
    let open = Popup::is_id_open(ui.ctx(), id);
    let d = if open { -2. } else { 2. };
    p.add(Shape::line(
        vec![end + vec2(-4., -d), end + vec2(0., d), end + vec2(4., -d)],
        Stroke::new(1.9_f32, if hit.hovered() { FG } else { DIM }),
    ));
    if capture {
        Popup::open_id(ui.ctx(), id);
    }
    if !open {
        ui.data_mut(|d| d.remove_temp::<Find>(find_id()));
    }
    Popup::menu(&hit)
        .align(RectAlign::TOP_END)
        .gap(5.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| picker(ui, a, plans));
}

#[derive(Clone, Default)]
struct Find {
    query: String,
    at: usize,
}
fn find_id() -> Id {
    Id::new("find a model")
}

/// One line to choose: a provider's model, and whether it hears audio.
type Entry = (Provider, String, bool);

/// Every model of every connected provider, starred ones first.
fn entries(a: &Producer, query: &str) -> Vec<(Option<Provider>, Vec<Entry>)> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    let fits = |p: Provider, id: &str| {
        let text = format!("{} {} {id}", p.title(), model_name(id)).to_lowercase();
        words.iter().all(|w| text.contains(w))
    };
    let models = |p: Provider| {
        a.connected(p)
            .into_iter()
            .flat_map(|c| &c.models)
            .filter(move |(id, _)| fits(p, id))
            .map(move |(id, audio)| (p, id.clone(), *audio))
    };
    let starred = |e: &Entry| {
        a.prefs
            .favorites
            .iter()
            .any(|(p, id)| (*p, id) == (e.0, &e.1))
    };
    let mut out = vec![(
        None,
        Provider::ALL
            .into_iter()
            .flat_map(models)
            .filter(starred)
            .collect::<Vec<_>>(),
    )];
    for p in Provider::ALL {
        out.push((Some(p), models(p).filter(|e| !starred(e)).collect()));
    }
    out
}

fn picker(ui: &mut Ui, a: &mut Producer, plans: &Plans) {
    ui.set_width(316.);
    ui.spacing_mut().item_spacing = vec2(4., 3.);
    ui.spacing_mut().button_padding = vec2(6., 4.);
    a.plans_wanted = true;
    let fresh = ui.data(|d| d.get_temp::<Find>(find_id()));
    let mut find = fresh.clone().unwrap_or_default();
    let (up, down, enter) = ui.input_mut(|i| {
        let mut key = |k| i.consume_key(Modifiers::NONE, k);
        (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter))
    });
    let search = ui.add(input_box(
        TextEdit::singleline(&mut find.query)
            .desired_width(f32::INFINITY)
            .char_limit(60)
            .hint_text(RichText::new("Find a model").color(DIM)),
        true,
    ));
    if fresh.is_none() {
        search.request_focus();
    }
    let groups = entries(a, find.query.trim());
    let count: usize = groups.iter().map(|g| g.1.len()).sum();
    if search.changed() {
        find.at = 0;
    }
    if down {
        find.at += 1;
    }
    if up {
        find.at = find.at.saturating_sub(1);
    }
    find.at = find.at.min(count.saturating_sub(1));
    let searching = !find.query.trim().is_empty();
    let mut chosen = None;
    let mut star = None;
    let mut sign_in = None;
    let height = (ui.ctx().screen_rect().height() * 0.5).clamp(160., 360.);
    ScrollArea::vertical()
        .id_salt("models")
        .max_height(height)
        .show(ui, |ui| {
            let mut row = 0;
            for (provider, models) in &groups {
                match provider {
                    None if models.is_empty() => continue,
                    None => label(ui, "Starred"),
                    Some(p) => {
                        let ready = a.connected(*p).is_some();
                        if searching && models.is_empty() {
                            continue;
                        }
                        // Everything it offers is starred already.
                        if ready && models.is_empty() {
                            continue;
                        }
                        ui.add_space(3.);
                        if heading(ui, a, *p, plans[slot(*p)].as_ref()) {
                            sign_in = Some(*p);
                        }
                    }
                }
                for (p, id, audio) in models {
                    let current =
                        *p == a.provider && a.connection.as_ref().is_some_and(|c| c.model == *id);
                    let marked = (searching || up || down || find.at > 0) && row == find.at;
                    let (hit, starred) =
                        model_row(ui, (*p, id, *audio), provider.is_none(), current, marked);
                    if marked && (up || down) {
                        hit.scroll_to_me(None);
                    }
                    if hit.clicked() || (enter && row == find.at && (searching || find.at > 0)) {
                        chosen = Some((*p, id.clone()));
                    }
                    if starred {
                        star = Some((*p, id.clone()));
                    }
                    row += 1;
                }
            }
            if count == 0 && searching {
                label(ui, "No model matches.");
            }
        });
    ui.data_mut(|d| d.insert_temp(find_id(), find));
    if let Some(entry) = star {
        let list = &mut a.prefs.favorites;
        match list.iter().position(|e| *e == entry) {
            Some(i) => {
                list.remove(i);
            }
            None => list.push(entry),
        }
        a.remember();
    }
    if let Some(p) = sign_in {
        a.sign_in(p);
    }
    if let Some((p, id)) = chosen {
        a.choose_model(p, &id);
        if a.connection
            .as_ref()
            .is_none_or(|c| c.available_efforts().is_empty())
        {
            ui.close();
        }
    }
    efforts(ui, a);
    ui.separator();
    if ui
        .add(
            InkButton::new(RichText::new("Accounts and limits…").color(DIM))
                .frame_when_inactive(false),
        )
        .clicked()
    {
        a.providers_wanted = true;
        ui.close();
    }
}

/// The provider's name with what is left of the plan, or a way to sign in.
fn heading(ui: &mut Ui, a: &Producer, p: Provider, plan: Option<&PlanLeft>) -> bool {
    let account = a.account(p);
    let mut sign_in = false;
    ui.horizontal(|ui| {
        ui.set_min_height(22.);
        ui.label(RichText::new(p.title()).size(12.).color(DIM));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match account.standing {
                Standing::Connected => {
                    if let Some(plan) = plan {
                        let left = format!("{} {:.0}% used", plan.name, plan.used * 100.);
                        let hit =
                            ui.label(RichText::new(left).size(11.5).color(ink_for(plan.used)));
                        if let Some(at) = plan.resets.and_then(crate::clock::upcoming) {
                            hit.on_hover_text(format!("Starts over {at}"));
                        }
                    }
                }
                Standing::Checking => {
                    ui.spinner();
                }
                _ => sign_in = ui.add(InkButton::new("Sign in").small()).clicked(),
            }
        });
    });
    sign_in
}

/// Returns the row and whether its star was pressed.
fn model_row(
    ui: &mut Ui,
    (p, id, audio): (Provider, &str, bool),
    starred: bool,
    current: bool,
    marked: bool,
) -> (Response, bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 8., 28.), Sense::hover());
    let key = ui.id().with(("model", slot(p), id));
    let star = Rect::from_min_max(r.right_top() - vec2(28., 0.), r.right_bottom());
    let hit = ui.interact(r.with_max_x(star.left()), key, Sense::click());
    let mark = ui.interact(star, key.with("star"), Sense::click());
    let name = model_name(id);
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, current, name.as_str())
    });
    let said = if starred { "Unstar" } else { "Star" };
    mark.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{said} {name}")));
    let painter = ui.painter();
    let face = quiet_face(painter, r, &hit, current || marked);
    if current {
        painter.circle_filled(face.left_center() + vec2(9., 0.), 3., ACCENT);
    }
    let mut job = LayoutJob::simple_singleline(name, FontId::proportional(13.), FG);
    job.wrap = TextWrapping::truncate_at_width((r.width() - 100.).max(60.));
    let g = painter.layout_job(job);
    painter.galley(
        ink_origin(&g, face.left_center() + vec2(20., 0.), Align::Min),
        g,
        FG,
    );
    if audio {
        anchored_text(
            painter,
            star.left_center() - vec2(4., 0.),
            Align::Max,
            "Hears audio",
            FontId::proportional(11.),
            MINT,
        );
    }
    if starred || mark.hovered() || hit.hovered() || mark.has_focus() {
        let ink = if starred { AMBER } else { DIM };
        icon(painter, star.center(), Icon::Bookmark, ink);
    }
    let mark = mark
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if starred { "Unstar" } else { "Keep at the top" });
    let hit = hit
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{} · {id}", p.title()));
    (hit, mark.clicked())
}

fn efforts(ui: &mut Ui, a: &mut Producer) {
    let Some(c) = &mut a.connection else { return };
    if c.available_efforts().is_empty() {
        return;
    }
    ui.separator();
    label(ui, "Thinking");
    let mut effort = c.effort.clone();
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
    c.effort = effort;
}

impl Producer {
    /// This thread's model from here on. The other threads keep theirs.
    pub(crate) fn choose_model(&mut self, p: Provider, id: &str) {
        if self.pinned() {
            return;
        }
        self.switch_route(p);
        self.restored_model = None;
        self.error = None;
        let Some(c) = &mut self.connection else {
            return self.resume();
        };
        if c.model != id && c.select_model(id) {
            self.audio &= c.audio;
        }
        self.audio &= c.audio;
        self.remember();
        self.ready_client();
    }
}

#[test]
fn one_menu_holds_every_providers_models() {
    let account = |models: &[&str]| Connected {
        model: models[0].into(),
        models: models.iter().map(|m| (m.to_string(), false)).collect(),
        ..Default::default()
    };
    let mut a = Producer {
        connection: Some(account(&["gpt-6", "gpt-6-mini"])),
        ..Default::default()
    };
    a.accounts[slot(Provider::Claude)] = Some(account(&["claude-opus-5-6", "claude-haiku-5-5"]));
    a.prefs.favorites = vec![(Provider::Claude, "claude-haiku-5-5".into())];
    let groups = entries(&a, "");
    assert_eq!(groups[0].1[0].1, "claude-haiku-5-5");
    assert_eq!(groups[1].1.len(), 2);
    assert!(groups[2].1.is_empty(), "Google is not connected");
    assert_eq!(groups[3].1.len(), 1, "A starred model is listed once");
    let found = entries(&a, "claude opus");
    assert_eq!(found.iter().map(|g| g.1.len()).sum::<usize>(), 1);
    // Another thread keeps its own model while this one moves on.
    let other = a.fresh();
    a.choose_model(Provider::Claude, "claude-haiku-5-5");
    assert_eq!(a.provider, Provider::Claude);
    assert_eq!(a.connection.as_ref().unwrap().model, "claude-haiku-5-5");
    assert_eq!(other.provider, Provider::OpenAI);
    assert_eq!(a.connected(Provider::OpenAI).unwrap().model, "gpt-6");
}
