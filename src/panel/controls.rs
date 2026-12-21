//! Account controls, sharing confirmation, and the Producer composer.

use super::*;
pub(super) fn account_header(
    ui: &mut Ui,
    a: &mut Producer,
    status: &mut String,
    capture_setup: bool,
    other_busy: bool,
) {
    let (r, setup) = ui.allocate_exact_size(vec2(92., 30.), Sense::hover());
    anchored_text(
        ui.painter(),
        r.left_center(),
        Align::Min,
        "Producer",
        bold(16.),
        FG,
    );
    // Settings is the sole entry point. The heading is only a placement anchor.
    Popup::from_response(&setup)
        .open_memory(None)
        .layout(Layout::top_down_justified(Align::Min))
        .gap(5.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            account_menu(ui, a, status, other_busy);
        });
    if capture_setup {
        Popup::open_id(ui.ctx(), Popup::default_response_id(&setup));
    }
    if !Popup::is_any_open(ui.ctx()) {
        a.confirm_logout = false;
    }
}
fn account_menu(ui: &mut Ui, a: &mut Producer, status: &mut String, other_busy: bool) {
    ui.set_width(270.);
    ui.label(title(a.provider.title(), 15.));
    if a.pinned() || other_busy {
        label(
            ui,
            "Finish running threads and this review before changing sign-in.",
        );
        return;
    }
    if let Some(c) = &a.connection {
        if a.provider != Provider::Google {
            ui.label(title(&c.identity, 14.));
        }
        ui.label(&c.model);
        if a.provider == Provider::Google {
            label(
                ui,
                "Signed in through Antigravity. The CLI keeps your email private.",
            );
            google_terms(ui);
        } else {
            label(
                ui,
                "Using your ChatGPT plan through the official Codex CLI and its shared sign-in.",
            );
            ui.hyperlink_to("Manage usage", picker::CHATGPT_USAGE);
        }
        if ui
            .ink_button("Reconnect")
            .on_hover_text("Refresh sign-in and models. Resets Auto edit and sharing approvals.")
            .clicked()
        {
            a.clear();
            a.connect();
            ui.close()
        }
        if a.provider == Provider::OpenAI {
            if ui
                .ink_button("Disconnect ChatGPT")
                .on_hover_text(
                    "Stop reconnecting and reset sharing approvals. Keeps Codex signed in.",
                )
                .clicked()
            {
                a.disconnect();
                ui.close();
                return;
            }
            if !a.confirm_logout && ui.ink_button("Sign out of Codex…").clicked() {
                a.confirm_logout = true;
            }
            if a.confirm_logout {
                ui.colored_label(
                    AMBER,
                    "This also signs out the shared Codex CLI and resets sharing approvals.",
                );
                if ui.ink_button("Cancel").clicked() {
                    a.confirm_logout = false;
                }
            }
            if a.confirm_logout && ui.ink_button("Confirm shared sign-out").clicked() {
                a.clear();
                a.prefs.disconnected[slot(a.provider)] = true;
                a.connection = None;
                a.error = None;
                a.audio = false;
                a.job = Some(Job::logout());
                a.logout = true;
                ui.close()
            }
        } else if ui
            .ink_button("Disconnect Google")
            .on_hover_text(
                "Stop reconnecting and reset sharing approvals. Keeps the CLI signed in.",
            )
            .clicked()
        {
            a.disconnect();
            ui.close()
        }
    } else if a.checking_account() {
        label(ui, "Checking your saved CLI session…");
        if ui.ink_button("Disconnect").clicked() {
            a.disconnect();
            ui.close();
        }
    } else {
        label(
            ui,
            "Vibe uses the official CLI and your existing plan. Your provider handles sign-in and usage limits. Vibe is independent of OpenAI and Google.",
        );
        if a.provider == Provider::Google {
            google_terms(ui);
        }
        if ui.ink_button("Sign in with this provider").clicked() {
            a.connect();
            ui.close();
        }
        ui.hyperlink_to("Get the official CLI", a.provider.install());
    }
    if a.provider == Provider::Google {
        ui.separator();
        ui.label(title("Switch Google accounts", 14.));
        label(
            ui,
            "Copying disconnects Vibe. Running the command signs out all local Antigravity clients.",
        );
        ui.hyperlink_to(
            "Sessions and retention",
            "https://github.com/cristonj/Vibe-DAW/blob/main/docs/guide.md#privacy-and-provider-terms",
        );
        if let Some(command) = crate::providers::google_logout_command() {
            ui.add(
                Label::new(
                    RichText::new(if cfg!(windows) {
                        "PowerShell · agy logout"
                    } else {
                        "Terminal · agy logout"
                    })
                    .monospace()
                    .size(12.),
                )
                .truncate(),
            )
            .on_hover_text(&command);
            if ui.ink_button("Copy sign-out command").clicked() {
                ui.ctx().copy_text(command);
                a.disconnect();
                *status = "Google sign-out command copied to clipboard".into();
                ui.close()
            }
        } else {
            ui.label("In the Antigravity CLI, type /logout to clear the shared login.");
        }
    }
}

/// What Antigravity's own terms ask people to know before they share work with it.
fn google_terms(ui: &mut Ui) {
    label(
        ui,
        "For adults 18 and over. On personal plans Google may review and use what you send, unless you turn that off in Antigravity’s settings.",
    );
    ui.hyperlink_to("Antigravity terms", "https://antigravity.google/terms");
}

pub(super) fn confirm(ui: &mut Ui, a: &mut Producer) {
    let Some(r) = &a.review else { return };
    let mut send = false;
    let mut fresh = false;
    let mut back = false;
    frame(BASE, 11, 10)
        .corner_radius(6.)
        .stroke(Stroke::new(1.0_f32, ACCENT))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(title("Review what you’re sharing", 15.));
            ui.label(&a.prompt);
            ui.separator();

            ui.label(title("Producer", 13.).color(MINT));
            if a.prefs.studio.producer_listen && a.connection.as_ref().is_some_and(|c| c.audio) {
                ui.label("Producer may request audio excerpts of the song and draft.");
            }
            let attachment = if r.audio {
                " · Mix attached"
            } else {
                " · No initial attachment"
            };
            ui.label(format!(
                "{} · {}{attachment}",
                a.provider.title(),
                a.route()
            ));
            ui.label(format!(
                "Shares song details, notes, lyrics, mix settings and {} recent turn(s).",
                r.history.len()
            ));
            send = ui.ink_button("Send request").clicked();
            if !r.history.is_empty() {
                fresh = ui.ink_button("Send without chat history").clicked();
            }
            back = ui.ink_button("Back to draft").clicked();
        });
    if (send || fresh)
        && let Some(mut req) = a.review.take()
    {
        if fresh {
            req.history.clear();
            a.producer_notes.clear();
        }
        a.submit(req);
    } else if back {
        a.review = None;
    }
}
fn quick_insert(ui: &mut Ui, a: &mut Producer, project: &Project, beat: f32, capture: bool) {
    let add = tool(
        ui,
        Icon::Attach,
        "Attach mix, mention a track or insert a prompt",
    );
    Popup::menu(&add).gap(5.).show(|ui| {
        insert_menu(ui, a, project, beat);
    });

    if capture {
        Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
    }
}
fn insert_menu(ui: &mut Ui, a: &mut Producer, project: &Project, beat: f32) {
    ui.set_width(248.);
    if let Some(c) = &a.connection {
        let attach = if a.audio { "Remove mix" } else { "Attach mix" };
        if ui
            .add_enabled(c.audio, InkButton::new(attach))
            .on_disabled_hover_text("Choose a model with audio support")
            .clicked()
        {
            a.audio = !a.audio;
            a.audio_beat = beat;
            ui.close();
        }
        label(
            ui,
            if c.audio {
                "Up to 12 seconds from the playhead, for this request only."
            } else {
                "This model accepts text only."
            },
        );
        ui.separator();
    }
    ui.label(title("Prompt starters", 14.));
    for (label, mode, text) in [
        (
            "Arrange a transition",
            Mode::Plan,
            "Plan a transition into the next section. Keep the groove and make the downbeat feel earned.",
        ),
        (
            "Tighten the pocket",
            Mode::Edit,
            "Tighten the pocket between the bass and drums. Keep intentional pushes and pulls.",
        ),
        (
            "Check vocal space",
            Mode::Ask,
            "Where might the lead get masked? Name the bars and one change I can audition.",
        ),
    ] {
        if ui.ink_button(label).clicked() {
            if a.permission == Permission::ReadOnly && mode == Mode::Edit {
                a.mode = Mode::Ask;
                a.prompt.push_str("How could I tighten the pocket between the bass and drums without losing the feel?");
            } else {
                a.mode = mode;
                a.prompt.push_str(text);
            }
            ui.close();
        }
    }
    if !project.tracks.is_empty() {
        ui.separator();
        ui.label(title("Mention a track", 14.));
        ui.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .max_height(5. * (ui.spacing().interact_size.y + 2.))
            .show(ui, |ui| {
                for (i, t) in project.tracks.iter().enumerate() {
                    let mention = track_mention(i, &t.name);
                    if ui.add(InkButton::new(&t.name).truncate()).clicked() {
                        a.prompt.push_str(&mention);
                        a.prompt.push(' ');
                        ui.close();
                    }
                }
            });
    }
    if a.prompt.chars().count() > MAX_PROMPT_CHARS {
        a.prompt = a.prompt.chars().take(MAX_PROMPT_CHARS).collect();
    }
}

pub(super) struct ContextSelection<'s> {
    pub clips: &'s std::collections::BTreeSet<(usize, usize)>,
    pub notes: &'s std::collections::BTreeSet<usize>,
    pub range: Option<(f32, f32)>,
    pub project: &'s Project,
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
    pub beat: f32,
    pub capture_skills: bool,
    pub capture_model: bool,
    pub capture_insert: bool,
    pub capture_permission: bool,
}

impl ContextSelection<'_> {
    fn snapshot(&self) -> crate::producer::MessageFocus {
        crate::producer::MessageFocus {
            focus: crate::producer::EditorFocus {
                clips: self.clips.clone(),
                notes: self.notes.clone(),
                range: self.range,
            },
            track: self.track,
            clip: self.clip,
            note: self.note,
            beat: self.beat,
        }
    }
}

fn actions(ui: &mut Ui, a: &mut Producer, selection: &ContextSelection<'_>, clip: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        ui.spacing_mut().button_padding.x = 6.;
        let mode = ui.add(
            InkButton::new(title(a.mode.name(), 13.).color(FG))
                .frame(false)
                .dropdown(),
        );
        Popup::menu(&mode).gap(5.).show(|ui| {
            ui.set_width(238.);
            let edit = match a.permission {
                Permission::ReadOnly => "Requires edit access",
                Permission::Review => "Propose changes to audition",
                Permission::AutoEdit => "Apply changes automatically",
            };
            for (m, text) in [
                (Mode::Edit, edit),
                (Mode::Ask, "Answer without editing"),
                (Mode::Plan, "Outline changes for review"),
            ] {
                if ui
                    .add_enabled(
                        m != Mode::Edit || a.permission != Permission::ReadOnly,
                        InkButton::selectable(a.mode == m, format!("{}  ·  {text}", m.name())),
                    )
                    .on_disabled_hover_text("Choose Review or Auto edit in thread permissions.")
                    .clicked()
                {
                    a.mode = m;
                    ui.close();
                }
            }
        });
        ui.add_space(9.);
        skills_ui(
            ui,
            a,
            selection.note.is_some(),
            clip,
            selection.capture_skills,
        );
        if let Some(t) = selection.project.tracks.get(selection.track)
            && ui.available_width() > 90.
        {
            let meter = &selection.project.meter;
            let bars = selection
                .range
                .map(|(a, b)| format!("Bars {}–{}", meter.bar_at(a), meter.bar_before(b)));
            let count = selection.clips.len()
                + usize::from(
                    selection
                        .clip
                        .is_some_and(|j| !selection.clips.contains(&(selection.track, j))),
                );
            let accent = tint(t.tint, color(selection.track));
            let ink = track_ink(accent);
            let mut parts = Vec::new();
            if let Some(bars) = &bars {
                parts.push(bars.clone());
            }
            if count > 1 {
                parts.push(format!("{count} clips"));
            } else if let Some((i, j)) = selection
                .clip
                .map(|j| (selection.track, j))
                .or_else(|| selection.clips.first().copied())
                && let Some(track) = selection.project.tracks.get(i)
                && let Some(c) = track.clips.get(j)
            {
                parts.push(format!("{} · {}", track.name, c.name));
            }
            if selection.notes.len() > 1 {
                parts.push(format!("{} notes", selection.notes.len()));
            }
            if parts.is_empty() {
                parts.push(t.name.clone());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    Label::new(RichText::new(parts.join(" · ")).size(12.).color(ink)).truncate(),
                )
                .on_hover_ui(|ui| {
                    if let Some(bars) = bars {
                        ui.strong(bars);
                    }
                    ui.label(format!("Focused track · {}", t.name));
                    let mut clips = selection.clips.clone();
                    if let Some(j) = selection.clip {
                        clips.insert((selection.track, j));
                    }
                    let tracks = clips
                        .iter()
                        .map(|&(i, _)| i)
                        .collect::<std::collections::BTreeSet<_>>();
                    if clips.len() > 1 {
                        ui.label(format!("{} clips · {} tracks", clips.len(), tracks.len()));
                    }
                    for (i, j) in clips {
                        if let Some(track) = selection.project.tracks.get(i)
                            && let Some(c) = track.clips.get(j)
                        {
                            ui.label(format!(
                                "{} · {} · {}",
                                track.name,
                                c.name,
                                meter.position(c.start)
                            ));
                        }
                    }
                    ui.weak("Selection gives Producer context. It does not lock edits.");
                });
            });
        }
    });
}

fn permission_menu(ui: &mut Ui, a: &mut Producer, busy: bool) {
    ui.set_width(248.);
    ui.label(title("Thread permissions", 14.));
    ui.separator();
    for (permission, name, detail) in [
        (Permission::ReadOnly, "Read only", "Answers and plans"),
        (Permission::Review, "Review", "Audition before keeping"),
        (
            Permission::AutoEdit,
            "Auto edit",
            "Apply edits automatically",
        ),
    ] {
        let row = InkButton::selectable(a.permission == permission, title(name, 13.))
            .right_text(RichText::new(detail).size(12.).color(DIM))
            .min_size(vec2(248., 30.));
        if ui.add_enabled(!busy, row).clicked() {
            a.set_permission(permission);
            if permission != Permission::AutoEdit {
                ui.close();
            }
        }
    }
    ui.separator();
    if !busy && a.permission == Permission::AutoEdit {
        if a.solo_edit() {
            ui.horizontal(|ui| {
                ui.label(title("Max passes", 13.));
                for n in 1..=3 {
                    if tab(ui, &n.to_string(), n == a.passes.max(1)).clicked() {
                        a.passes = n;
                    }
                }
            });
            label(
                ui,
                "Each pass sends a separate request with the latest song and chat. Stops early if no edits are needed.",
            );
        } else {
            label(
                ui,
                "More passes require a solo Edit without attachments, a clip lock or a sharing review.",
            );
        }
    }
    let hint = if busy {
        "Stop this request before changing permissions."
    } else {
        "In Edit mode, Auto edit can change this song in the background. Undo each reply separately."
    };
    label(ui, hint);
}

fn permissions(ui: &mut Ui, a: &mut Producer, capture: bool) {
    let busy = a.busy();
    let (name, ink) = match a.permission {
        Permission::ReadOnly => ("Read only", DIM),
        Permission::Review => ("Review", FG),
        Permission::AutoEdit if a.solo_edit() && a.passes == 3 => ("Auto edit ×3", MINT),
        Permission::AutoEdit if a.solo_edit() && a.passes == 2 => ("Auto edit ×2", MINT),
        Permission::AutoEdit => ("Auto edit", MINT),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = vec2(6., 4.);
        let trigger = ui
            .add(InkButton::new(title(name, 12.5).color(ink)).frame_when_inactive(false).dropdown())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Thread permissions");
        Popup::menu(&trigger).close_behavior(PopupCloseBehavior::CloseOnClickOutside).gap(5.).show(|ui| {
            permission_menu(ui, a, busy);
        });
        if capture {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&trigger));
        }
        let freshness;
        let live = activity::status(a);
        let (info, hint) = if a.sending && a.can_chain() && a.remaining > 0 {
            ("Auto passes on", "Adding a Send next instruction replaces the remaining automatic passes.")
        } else if a.sending && a.can_chain() && !a.prompt.trim().is_empty() {
            (
                "Send next is automatic",
                "Send next shares the latest song and recent chat after this reply. Queue draft waits for you.",
            )
        } else if let Some(now) = live {
            freshness = activity::freshness(now);
            (freshness.as_str(), "Time since the last update. Stop cancels the request without sending it again.")
        } else if a.connection.is_none() {
            ("Thread permissions", "Choose what this thread can do before signing in.")
        } else if a.needs_review() {
            ("Review recipients first", "Check which models receive your song and recent chat before sending.")
        } else if a.audio {
            (
                "Shares mix, song and chat",
                "Shares the attached mix, song details and up to three recent turns with this provider.",
            )
        } else {
            (
                "Shares song and chat",
                "Shares track names, notes, lyrics, mix settings and up to three recent turns with this provider.",
            )
        };
        let (r, hint_hit) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
        anchored_text(
            &ui.painter().with_clip_rect(r),
            r.right_center(),
            Align::Max,
            info,
            FontId::proportional(11.5),
            if live.is_some_and(|state| state.idle.as_secs() >= 60) {
                AMBER
            } else if a.audio {
                MINT
            } else {
                DIM
            },
        );
        hint_hit.on_hover_text(hint);
    });
}

fn round_action(ui: &mut Ui, stop: bool, available: bool, hint: &str) -> Response {
    let (r, hit) = ui.allocate_exact_size(
        vec2(30., 30.),
        if available {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let ink = if stop {
        FG
    } else {
        VIOLET.lerp_to_gamma(FG, 0.38)
    };
    let fill = if !available {
        BORDER
    } else if hit.is_pointer_button_down_on() {
        ink.lerp_to_gamma(BASE, 0.22)
    } else if hit.hovered() {
        ink.lerp_to_gamma(FG, 0.25)
    } else {
        ink
    };
    let p = ui.painter();
    if !stop && available {
        brand_face(
            p,
            hit.id,
            Rect::from_center_size(r.center(), Vec2::splat(29.)),
            14.5,
            false,
            if hit.hovered() { 0.35 } else { 0.17 },
        );
    } else {
        p.circle_filled(r.center(), 14.5, fill);
    }
    if hit.has_focus() {
        p.circle_stroke(r.center(), 16., Stroke::new(1.0_f32, FG));
    }
    if stop {
        p.rect_filled(
            Rect::from_center_size(r.center(), Vec2::splat(10.)),
            2.,
            BASE,
        );
    } else {
        icon(
            p,
            r.center(),
            Icon::Send,
            if available { BASE } else { DIM },
        );
    }
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, available, hint));
    hit.on_hover_text(hint).on_hover_cursor(if available {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Default
    })
}

fn running_actions(ui: &mut Ui, a: &mut Producer, submit: bool, selection: &ContextSelection<'_>) {
    let elapsed = a.started.map_or(0, |t| t.elapsed().as_secs());
    let drafting = a.sending && !a.prompt.trim().is_empty();
    let chain = drafting && a.can_chain();
    let live = activity::status(a);
    let stage = if a.logout {
        "Signing out"
    } else {
        live.map_or("Working", |v| v.stage)
    };
    let time = format!("{}:{:02}", elapsed / 60, elapsed % 60);
    let text = if a.sending { time } else { stage.to_owned() };
    // The timeline and this pinned status both follow real events. Avoid an
    // always-animating spinner while the provider is silent for several minutes.
    let p = ui.painter().clone();
    let font = FontId::proportional(12.);
    let label = p.layout_no_wrap(text, font.clone(), DIM);
    let available = (ui.available_width() - 54.).max(44.);
    let label = if label.size().x > available {
        let mut job = text::LayoutJob::simple_singleline(label.text().into(), font, DIM);
        job.wrap = text::TextWrapping::truncate_at_width(available);
        p.layout_job(job)
    } else {
        label
    };
    let (r, _) = ui.allocate_exact_size(vec2(label.size().x + 16., 30.), Sense::hover());
    let dot = r.left_center() + vec2(5., 0.);
    if let Some(live) = live {
        activity::signal(ui, dot, 3., live);
    } else {
        p.circle_filled(dot, 3., DIM);
    }
    p.galley(
        ink_origin(&label, r.left_center() + vec2(16., 0.), Align::Min),
        label,
        DIM,
    );
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if round_action(ui, true, true, if a.sending { "Stop response" } else { "Cancel connection" }).clicked() {
            a.cancel();
            return;
        }
        if drafting {
            ui.spacing_mut().button_padding.x = 6.;
            let steer = a.can_steer();
            if steer
                && (ui
                    .add(InkButton::new(title("Steer", 12.).color(MINT)))
                    .on_hover_text("Producer reads this while it works and adjusts the same reply.")
                    .clicked()
                    || (submit && !ui.input(|i|i.modifiers.command)))
            {
                a.steer(selection.snapshot());
                return;
            }
            if chain {
                let room = a.followups.len() < MAX_DRAFTS;
                let next = ui
                    .add_enabled(room, InkButton::new(title("Send next", 12.).color(if steer { DIM } else { MINT })))
                    .on_hover_text("Ctrl/Cmd+Enter · Send after this reply using the latest song and recent chat. Uses your provider plan.")
                    .on_disabled_hover_text("Eight automatic follow-ups queued");
                if room && (next.clicked() || submit && ui.input(|i|i.modifiers.command)) {
                    a.enqueue_followup(selection.snapshot());
                }
                if steer {
                    return;
                }
            }
            let room = a.queue.len() < MAX_DRAFTS;
            let queue = ui
                .add_enabled(room, InkButton::new(title("Queue draft", 12.)))
                .on_hover_text("Save for review. Nothing sends automatically.")
                .on_disabled_hover_text("Eight drafts queued");
            if room && (queue.clicked() || (submit && (!chain || !ui.input(|i|i.modifiers.command)))) {
                a.queue.push(std::mem::take(&mut a.prompt));
            }
        }
    });
}

const COMMANDS: [&str; 8] = [
    "/ask",
    "/plan",
    "/edit",
    "/new",
    "/clear",
    "/model",
    "/variations",
    "/compare",
];

fn query(prompt: &str, cursor: usize) -> Option<std::ops::Range<usize>> {
    let end = prompt
        .char_indices()
        .nth(cursor)
        .map_or(prompt.len(), |(i, _)| i);
    let prefix = &prompt[..end];
    if prefix.starts_with('/') && !prefix.contains(char::is_whitespace) {
        return Some(0..end);
    }
    let start = prefix.rfind('@')?;
    (prefix[..start]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace)
        && !prefix[start..].contains(char::is_whitespace))
    .then_some(start..end)
}

fn track_mention(index: usize, name: &str) -> String {
    format!("@{name} (track ID {index})")
}

fn choices(project: &Project, filter: &str) -> Vec<String> {
    if filter.starts_with('/') {
        return COMMANDS
            .iter()
            .filter(|s| s.starts_with(filter))
            .map(|s| s.to_string())
            .collect();
    }
    let needle = filter[1..].to_lowercase();
    let mut items = vec![];
    let mut add = |token: String| {
        if token.to_lowercase().contains(&needle) {
            items.push(token)
        }
    };
    for (i, t) in project.tracks.iter().enumerate() {
        add(track_mention(i, &t.name));
    }
    for (i, t) in project.tracks.iter().enumerate() {
        for (j, c) in t.clips.iter().enumerate() {
            add(format!(
                "@{} (clip ID {j}, track ID {i}, beat {})",
                c.name, c.start
            ));
        }
    }
    for (i, c) in project.cues.iter().enumerate() {
        add(format!("@{} (cue ID {i}, beat {})", c.text, c.start));
    }
    items
}

fn insert_mention(
    prompt: &mut String,
    range: std::ops::Range<usize>,
    token: &str,
) -> Option<usize> {
    let cursor = prompt[..range.start].chars().count() + token.chars().count() + 1;
    if cursor + prompt[range.end..].chars().count() > MAX_PROMPT_CHARS {
        return None;
    }
    prompt.replace_range(range, &format!("{token} "));
    Some(cursor)
}

#[derive(Clone, Default)]
struct MenuState {
    query: String,
    index: usize,
    dismissed: bool,
}

#[derive(Default)]
struct Suggestions {
    state: MenuState,
    items: Vec<String>,
    range: std::ops::Range<usize>,
    accept: bool,
    navigate: bool,
}

impl Suggestions {
    fn before_input(ui: &mut Ui, id: Id, a: &Producer, project: &Project) -> Self {
        let key = id.with("autocomplete");
        let cursor = TextEdit::load_state(ui.ctx(), id)
            .and_then(|s| s.cursor.char_range())
            .filter(|r| r.is_empty())
            .map(|r| r.primary.index);
        let Some(range) = cursor
            .filter(|_| ui.memory(|m| m.has_focus(id)))
            .and_then(|c| query(&a.prompt, c))
        else {
            ui.data_mut(|d| d.remove::<MenuState>(key));
            return Self::default();
        };
        let filter = &a.prompt[range.clone()];
        let mut state = ui
            .data(|d| d.get_temp::<MenuState>(key))
            .unwrap_or_default();
        if state.query != filter {
            state = MenuState {
                query: filter.into(),
                ..Default::default()
            };
        }
        if state.dismissed {
            return Self::default();
        }
        let mut items = choices(project, filter);
        items.retain(|s| {
            !s.starts_with('/')
                || s == "/clear"
                || (!a.busy() && (s != "/edit" || a.permission != Permission::ReadOnly))
        });
        let n = items.len();
        if n == 0 {
            return Self::default();
        }
        state.index = state.index.min(n - 1);
        let previous = state.index;
        let accept = ui.input_mut(|i| {
            let mut pressed = |key| i.modifiers.is_none() && i.consume_key(Modifiers::NONE, key);
            if pressed(Key::Escape) {
                state.dismissed = true;
            }
            if pressed(Key::ArrowDown) {
                state.index = (state.index + 1) % n;
            }
            if pressed(Key::ArrowUp) {
                state.index = (state.index + n - 1) % n;
            }
            pressed(Key::Enter) || pressed(Key::Tab)
        });
        ui.data_mut(|d| d.insert_temp(key, state.clone()));
        Self {
            navigate: previous != state.index,
            state,
            items,
            range,
            accept,
        }
    }
    fn show(
        &mut self,
        ui: &mut Ui,
        input: &Response,
        a: &mut Producer,
        new_thread: &mut bool,
        open_model: &mut bool,
    ) {
        if input.changed() {
            ui.ctx().request_repaint();
            return;
        }
        if self.items.is_empty() || self.state.dismissed {
            return;
        }
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                input.id,
                EventFilter {
                    tab: true,
                    escape: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            )
        });
        Popup::from_response(input)
            .open(true)
            .align(RectAlign::TOP_START)
            .show(|ui| {
                ui.set_width(input.rect.width().clamp(140., 340.));
                ScrollArea::vertical().max_height(170.).show(ui, |ui| {
                    for (i, item) in self.items.iter().enumerate() {
                        let hit = ui.add(
                            InkButton::selectable(i == self.state.index, item.as_str()).truncate(),
                        );
                        if i == self.state.index && self.navigate {
                            hit.scroll_to_me(None);
                        }
                        if hit.clicked() {
                            self.state.index = i;
                            self.accept = true;
                        }
                    }
                });
            });
        if !self.accept {
            return;
        }
        let item = self.items[self.state.index].as_str();
        let cursor = if item.starts_with('/') {
            a.prompt.replace_range(self.range.clone(), "");
            match item {
                "/ask" => a.mode = Mode::Ask,
                "/plan" => a.mode = Mode::Plan,
                "/edit" => a.mode = Mode::Edit,
                "/new" => *new_thread = true,
                "/clear" => a.prompt.clear(),
                "/model" => *open_model = true,
                "/variations" => {
                    a.mode = Mode::Edit;
                    a.prompt.insert_str(0,"Keep the original safe and make two named alternatives for ");
                }
                "/compare" => a.prompt.insert_str(0,"Compare the current mix with the other versions and explain what to listen for. "),

                _ => unreachable!(),
            }
            a.prompt.chars().count()
        } else {
            let Some(cursor) = insert_mention(&mut a.prompt, self.range.clone(), item) else {
                return;
            };
            cursor
        };
        if let Some(mut state) = TextEdit::load_state(ui.ctx(), input.id) {
            state
                .cursor
                .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(cursor))));
            state.store(ui.ctx(), input.id);
        }
        input.request_focus();
    }
}

#[test]
fn slash_commands_match_only_at_the_start() {
    assert_eq!(query("/pl", 3), Some(0..3));
    assert_eq!(choices(&Project::default(), "/pl"), ["/plan"]);
    assert_eq!(query("try /ask", 8), None);
    assert_eq!(query("/ask why", 8), None);
}

#[test]
fn mention_replaces_only_the_query_and_preserves_unicode() {
    let mut prompt = "é @ba here".to_owned();
    let range = query(&prompt, 5).unwrap();
    let token = "@Bass (track ID 2)";
    assert_eq!(
        insert_mention(&mut prompt, range, token),
        Some(3 + token.len())
    );
    assert_eq!(prompt, "é @Bass (track ID 2)  here");
    assert!(query("mail@example", 12).is_none());
}

fn followup_chips(ui: &mut Ui, a: &mut Producer) {
    const PREVIEW_CHARS: usize = 22;
    if a.can_chain() && !a.followups.is_empty() {
        ScrollArea::horizontal()
            .id_salt(("queued", a.chat_id))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut remove = None;
                    for (i, (s, _)) in a.followups.iter().enumerate() {
                        let preview = s.split_whitespace().collect::<Vec<_>>().join(" ");
                        let short: String = preview.chars().take(PREVIEW_CHARS).collect();
                        if ui
                            .add(InkButton::new(title(format!("{}  {short}  ×", i + 1), 12.)))
                            .on_hover_text(format!("Remove follow-up: {s}"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    }
                    if let Some(i) = remove {
                        a.followups.remove(i);
                    }
                });
            });
    }
}

fn composer_actions(
    ui: &mut Ui,
    a: &mut Producer,
    selection: &ContextSelection<'_>,
    open_model: bool,
    has_target: bool,
    submit: bool,
) -> bool {
    let mut send = false;
    quick_insert(
        ui,
        a,
        selection.project,
        selection.beat,
        selection.capture_insert,
    );
    let right = if a.connection.is_some() { 30. } else { 65. };
    let width = (ui.available_width() - right - 4.).min(288.);
    picker::model_button(ui, a, width, open_model);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if a.busy() {
            return;
        }
        if a.checking_account() {
            ui.add(Spinner::new().size(14.))
                .on_hover_text("Checking your saved CLI session");
        } else if a.connection.is_none() {
            if ui
                .add_sized(
                    [63., 29.],
                    InkButton::new(title("Sign in", 13.).color(BASE))
                        .fill(ACCENT.lerp_to_gamma(FG, 0.3))
                        .corner_radius(7.),
                )
                .on_hover_text("Use your subscription through the official CLI")
                .clicked()
            {
                a.connect();
            }
        } else {
            let allowed =
                !a.prompt.trim().is_empty() && (!a.active_skills().clip_only || has_target);
            let hint = if a.needs_review() {
                "Review & send"
            } else if a.audio {
                "Send with audio"
            } else {
                shortcut!("Send · ", "Enter")
            };
            let action = round_action(ui, false, allowed, hint);
            send = allowed && (action.clicked() || submit);
        }
    });
    send
}

pub(super) fn composer(
    ui: &mut Ui,
    a: &mut Producer,
    selection: ContextSelection<'_>,
    focus: &mut bool,
    new_thread: &mut bool,
) {
    let ContextSelection {
        project,
        track,
        clip,
        note,
        beat,
        ..
    } = selection;
    let target = project
        .tracks
        .get(track)
        .and_then(|t| t.clips.get(clip?))
        .filter(|c| c.sample.is_none());
    let busy = a.busy();
    let mut open_model = selection.capture_model;
    let mut send = false;
    let mut submit = false;
    let id = ui.make_persistent_id(("prompt", a.chat_id));
    let active = ui.memory(|m| m.has_focus(id));
    if active
        && a.prompt.is_empty()
        && !a.busy()
        && let Some(last) = a.history.last()
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp))
    {
        a.prompt.clone_from(&last.question);
        if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
            state
                .cursor
                .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(
                    a.prompt.chars().count(),
                ))));
            state.store(ui.ctx(), id);
        }
    }
    let fill = Color32::from_rgb(24, 27, 42);
    let border = if active {
        ACCENT.lerp_to_gamma(BORDER, 0.32)
    } else {
        Color32::from_rgb(63, 68, 91)
    };
    if !busy {
        actions(ui, a, &selection, target.map(|t| t.name.as_str()));
    }
    let locked = a.active_skills().clip_only;
    if !busy && (locked || a.audio) {
        ui.horizontal(|ui| {
            if a.audio {
                let seconds = crate::audio::preview_seconds(project, a.audio_beat);
                let mix = format!(
                    "Mix · Bar {} · {seconds:.1}s  ×",
                    project.meter.bar_at(a.audio_beat)
                );
                if ui
                    .add(InkButton::new(title(mix, 12.).color(MINT)))
                    .on_hover_text("Remove audio from this request")
                    .clicked()
                {
                    a.audio = false;
                }
            }
            if locked {
                let scope = target.map_or("Select MIDI clip", |t| &t.name);
                if ui
                    .add(
                        InkButton::new(title(format!("Only {scope}  ×"), 12.).color(AMBER))
                            .truncate(),
                    )
                    .on_hover_text("Remove the clip restriction")
                    .clicked()
                {
                    a.skills.clip_only = false;
                }
            }
        });
    }
    let shell = frame(fill, 9, 8)
        .shadow(epaint::Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(82),
        })
        .corner_radius(12.)
        .stroke(Stroke::new(1.0_f32, border))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.;
            followup_chips(ui, a);
            ScrollArea::vertical()
                .id_salt(("draft", a.chat_id))
                .max_height(57.)
                .min_scrolled_height(53.)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut menu = Suggestions::before_input(ui, id, a, project);
                    submit = active
                        && ui.input_mut(|i| {
                            i.consume_key(Modifiers::COMMAND, Key::Enter)
                                || (!i.modifiers.shift
                                    && i.consume_key(Modifiers::NONE, Key::Enter))
                        });
                    let hint = if a.sending {
                        if a.can_steer() {
                            "Steer now or queue a follow-up…"
                        } else {
                            "Draft a follow-up…"
                        }
                    } else {
                        match a.mode {
                            Mode::Edit => "Describe a change, @ track or / command",
                            Mode::Ask => "Ask about this song or @ a track…",
                            Mode::Plan => "What should the plan achieve?",
                        }
                    };
                    let input = ui.add(
                        TextEdit::multiline(&mut a.prompt)
                            .id(id)
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .margin(Margin::symmetric(3, 2))
                            .hint_text(RichText::new(hint).color(DIM))
                            .frame(false)
                            .char_limit(MAX_PROMPT_CHARS),
                    );
                    if input.gained_focus() {
                        a.ready_client();
                    }
                    menu.show(ui, &input, a, new_thread, &mut open_model);
                    if *focus {
                        input.request_focus();
                        *focus = false;
                    }
                });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                if busy {
                    running_actions(ui, a, submit, &selection);
                } else {
                    send =
                        composer_actions(ui, a, &selection, open_model, target.is_some(), submit);
                }
            });
        });
    inset(ui.painter(), shell.response.rect.shrink(1.), 11.);
    permissions(ui, a, selection.capture_permission);
    if send {
        a.request(Request {
            focus: selection.snapshot().focus,
            project: project.clone(),
            track,
            clip,
            note,
            skills: a.active_skills(),
            beat: if a.audio { a.audio_beat } else { beat },
            audio: a.audio,
            ask: a.mode != Mode::Edit,
            prompt: a.prompt.clone(),
            history: vec![],
            conversation: None,
        });
    }
}

#[test]
fn signed_out_thread_permissions_fit_the_narrow_composer() {
    fn ink(out: &FullOutput, name: &str) -> Rect {
        // The menu is painted after its trigger, which repeats the selected label.
        out.shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == name => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing permission {name}"))
    }
    for scale in [1., 1.25, 2.] {
        let ctx = Context::default();
        install_fonts(&ctx);
        let mut a = Producer::default();
        let draw = |a: &mut Producer, events| {
            let mut raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                events,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            ctx.run(raw, |ctx| {
                SidePanel::right("composer")
                    .exact_width(288.)
                    .frame(frame(PANEL, 15, 12))
                    .show(ctx, |ui| {
                        ui.add_space(565.);
                        permissions(ui, a, false);
                    });
            })
        };
        let click = |a: &mut Producer, pos| {
            for pressed in [true, false] {
                draw(
                    a,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        draw(&mut a, vec![]);
        let toggle = ink(&draw(&mut a, vec![]), "Auto edit");
        click(&mut a, toggle.center());
        for _ in 0..3 {
            draw(&mut a, vec![]);
        }
        let menu = draw(&mut a, vec![]);
        for (name, detail) in [
            ("Read only", "Answers and plans"),
            ("Review", "Audition before keeping"),
            ("Auto edit", "Apply edits automatically"),
        ] {
            let right = ink(&menu, detail);
            let left = ink(&menu, name);
            assert!((left.center().y - right.center().y).abs() * scale < 1.);
            assert!(left.right() + 6. < right.left() && right.right() <= 1000.);
        }
        click(&mut a, ink(&menu, "Read only").center());
        assert!(a.permission == Permission::ReadOnly && a.mode == Mode::Ask);
    }
}
