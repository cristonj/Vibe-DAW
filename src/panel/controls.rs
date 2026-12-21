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
        if a.provider == Provider::OpenAI {
            ui.label(title(&c.identity, 14.));
        }
        ui.label(&c.model);
        if a.provider == Provider::Google {
            label(
                ui,
                "Signed in through Antigravity. The CLI keeps your email private.",
            );
            google_terms(ui);
        } else if a.provider == Provider::Claude {
            label(
                ui,
                "Claude Code handles sign-in and billing. Listening is disabled. Audio attachments share measurements only.",
            );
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
            .ink_button(if a.provider == Provider::Claude {
                "Disconnect Claude"
            } else {
                "Disconnect Google"
            })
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
            if a.provider == Provider::Claude {
                "Sign in through Claude Code with claude auth login, then check the connection here. Listening is disabled."
            } else {
                "Your provider handles sign-in and usage limits through its official CLI."
            },
        );
        if a.provider == Provider::Google {
            google_terms(ui);
        }
        if ui
            .ink_button(if a.provider == Provider::Claude {
                "Check Claude Code sign-in"
            } else {
                "Sign in with this provider"
            })
            .clicked()
        {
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
            if a.provider == Provider::Claude {
                ui.label("Listening disabled for Claude · Audio measurements only");
            }
            if a.prefs.studio.producer_listen && a.connection.as_ref().is_some_and(|c| c.audio) {
                ui.label("Producer may request audio excerpts of the song and draft.");
            }
            let attachment = if r.audio { " · Mix attached" } else { "" };
            if !r.attachments.is_empty() {
                let hears = a.connection.as_ref().is_some_and(|c| c.audio);
                ui.label(title("Files shared for this request", 13.).color(MINT));
                for f in &r.attachments {
                    let line = format!("{} · {}", f.description(hears), f.name);
                    ui.add(Label::new(&line).truncate()).on_hover_text(line);
                }
            }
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
fn quick_insert(ui: &mut Ui, a: &mut Producer, s: &ContextSelection<'_>) {
    let add = tool(ui, Icon::Attach, "Add files, mention something or dictate");
    Popup::menu(&add).gap(6.).show(|ui| insert_menu(ui, a, s));
    if s.capture_insert || s.capture_skills {
        Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
    }
}
fn insert_menu(ui: &mut Ui, a: &mut Producer, s: &ContextSelection<'_>) {
    ui.set_width(240.);
    ui.spacing_mut().item_spacing.y = 2.;
    let row = |glyph, name: &str| {
        InkButton::new(name.to_owned())
            .leading(glyph, DIM)
            .min_size(vec2(0., 31.))
    };
    let ready = !a.inputs.pending();
    if ui
        .add_enabled(ready, row(Icon::File, "Attach files…"))
        .on_hover_text("Images, audio, text or other files · Drop them here too")
        .clicked()
    {
        a.inputs.add(ui.ctx(), compose::Source::Pick);
    }
    if ui
        .add_enabled(ready, row(Icon::Image, "Paste image"))
        .clicked()
    {
        a.inputs.add(ui.ctx(), compose::Source::Clipboard);
    }
    if ui
        .add_enabled(ready, row(Icon::Mic, "Dictate locally"))
        .on_hover_text("Use the default microphone. Only text is added to your draft.")
        .clicked()
    {
        a.inputs.dictate(ui.ctx());
    }
    ui.separator();
    if ui
        .add(row(Icon::Mention, "Mention in song…"))
        .on_hover_text("Search tracks, clips, effects, instruments, samples and lyrics")
        .clicked()
    {
        append(a, "@");
    }
    if ui
        .add(row(Icon::Brain, "Use a skill").right_text("$"))
        .clicked()
    {
        append(a, "$");
    }
    let bars = s.range.map(|(start, end)| {
        format!(
            "Bars {}–{}",
            s.project.meter.bar_at(start),
            s.project.meter.bar_before(end)
        )
    });
    if ui
        .add(row(
            Icon::Bookmark,
            bars.as_deref().unwrap_or("Mention playhead"),
        ))
        .clicked()
    {
        let token = if let (Some(bars), Some((start, end))) = (bars, s.range) {
            format!("@{bars} (beats {start}–{end}) ")
        } else {
            format!("@Playhead (beat {}) ", s.beat)
        };
        append(a, &token);
    }
    if ui
        .add_enabled(
            a.connection.as_ref().is_some_and(|c| c.audio),
            row(
                Icon::AudioFile,
                if a.audio { "Remove mix" } else { "Attach mix" },
            )
            .right_text("12 s"),
        )
        .on_hover_text("Up to 12 seconds from the playhead for this message")
        .on_disabled_hover_text(if a.provider == Provider::Claude {
            "Listening is disabled for Claude"
        } else {
            "Choose a model with audio input"
        })
        .clicked()
    {
        a.audio = !a.audio;
        a.audio_beat = s.beat;
    }
    ui.separator();
    let pin = ui.add(row(Icon::Pin, "Pinned skills & clip lock").right_text("›"));
    containers::menu::SubMenu::new().show(ui, &pin, |ui| {
        let clip = s
            .clip
            .and_then(|j| s.project.tracks.get(s.track)?.clips.get(j))
            .filter(|c| c.sample.is_none());
        let guides = a.active_skills().guides(s.note.is_some(), a.audio);
        skills_menu(
            ui,
            a,
            clip.map(|c| c.name.as_str()),
            a.skills.clip_only,
            &guides,
        );
    });
    let starters = ui.add(row(Icon::Pen, "Prompt starters").right_text("›"));
    containers::menu::SubMenu::new().show(ui,&starters,|ui|{
            ui.set_width(204.);
            for (label, text) in [
                ("Arrange a transition","Plan a transition into the next section. Keep the groove and make the downbeat feel earned."),
                ("Tighten the pocket","Tighten the pocket between the bass and drums. Keep intentional pushes and pulls."),
                ("Check vocal space","Where might the lead get masked? Name the bars and one change I can audition."),
                ("Fit lyrics","Fit these lyrics to the track, leaving space to breathe."),
                ("Compare versions","Compare this mix with the previous version. What changed and where should I listen?"),
            ] {
                if ui.ink_button(label).clicked(){
                    append(a,text);
                    ui.close();
                }
            }
        });
}
fn append(a: &mut Producer, text: &str) {
    let space = !a.prompt.is_empty() && !a.prompt.ends_with(char::is_whitespace);
    if a.prompt.chars().count() + text.chars().count() + usize::from(space) > MAX_PROMPT_CHARS {
        a.error = Some("Make room in the draft first.".into());
        return;
    }
    if space {
        a.prompt.push(' ')
    }
    a.prompt.push_str(text);
    a.inputs.focus_end = true;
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

fn context_row(ui: &mut Ui, selection: &ContextSelection<'_>) {
    ui.horizontal(|ui| {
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
                "More passes require a single request without attachments, a clip lock or a sharing review.",
            );
        }
    }
    let hint = if busy {
        "Stop this request before changing permissions."
    } else {
        "Auto edit can change this song in the background. Undo each reply separately."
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
        } else if !a.inputs.files.is_empty() {
            ("Review files first", "Confirm the files and provider before sending.")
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
        icon(p, r.center(), Icon::Stop, BASE);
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
                    .on_hover_text(if a.provider == Provider::Google {
                        "Interrupt Gemini and continue on the same draft. This uses another prompt."
                    } else {
                        "Producer reads this while it works and adjusts the same reply."
                    })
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

const COMMANDS: [&str; 5] = ["/new", "/clear", "/model", "/variations", "/compare"];

fn query(prompt: &str, cursor: usize) -> Option<std::ops::Range<usize>> {
    let end = prompt
        .char_indices()
        .nth(cursor)
        .map_or(prompt.len(), |(i, _)| i);
    let prefix = &prompt[..end];
    if prefix.starts_with('/') && !prefix.contains(char::is_whitespace) {
        return Some(0..end);
    }
    let start = prefix.rfind(['@', '$'])?;
    if prefix[start..].starts_with('$') && prefix[start..].contains(char::is_whitespace) {
        return None;
    }
    (prefix[..start]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace)
        && !prefix[start..].contains(['\n', '(', ')', ',', '!', '?'])
        && prefix.len() - start <= 96)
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
    if filter.starts_with('$') {
        return TASKS
            .iter()
            .chain(STYLES)
            .map(Guide::token)
            .filter(|t| t.contains(&needle))
            .collect();
    }
    let words = needle.split_whitespace().collect::<Vec<_>>();
    let mut items = vec![];
    let mut add = |token: String, tags: &str| {
        let lower = token.to_lowercase();
        if words
            .iter()
            .all(|w| lower.contains(*w) || tags.contains(*w))
        {
            let rank = if lower[1..].starts_with(needle.trim()) {
                0
            } else if lower.contains(needle.trim()) {
                1
            } else {
                2
            };
            items.push((rank, token));
        }
    };
    for (i, t) in project.tracks.iter().enumerate() {
        add(
            track_mention(i, &t.name),
            if t.bus { "bus" } else { "track" },
        );
    }
    add("@Master (master channel)".into(), "mix");
    add(
        format!("@Loop (beats {}–{})", project.loop_start, project.loop_end),
        "range",
    );
    for (i, t) in project.tracks.iter().enumerate() {
        let channel = format!("{} · track ID {i}", t.name);
        let voice = t
            .sampler
            .as_ref()
            .map_or(t.sound.name(), |s| s.name.as_str());
        add(format!("@{voice} (instrument · {channel})"), "instrument");
        for (j, slot) in t.inserts.iter().enumerate() {
            add(
                format!("@{} (insert {j} · {channel})", slot.name),
                "effect plugin vst",
            );
        }
        for (j, c) in t.clips.iter().enumerate() {
            add(
                format!("@{} (clip ID {j} · {channel} · beat {})", c.name, c.start),
                "clip",
            );
            if let Some(n) = c.sample {
                add(
                    format!("@{} (sample project-{n} · {channel})", c.name),
                    "sample audio",
                );
            }
        }
    }
    for (i, c) in project.cues.iter().enumerate() {
        add(
            format!(
                "@{} (cue ID {i} · beat {})",
                c.text.replace('\n', " "),
                c.start
            ),
            "lyrics marker",
        );
    }
    for (channel, fx) in std::iter::once(("Master".to_owned(), &project.master_fx)).chain(
        project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("{} · track ID {i}", t.name), &t.fx)),
    ) {
        for (name, on) in [
            ("EQ", !fx.eq.is_empty()),
            ("Compressor", fx.compressor.is_some()),
            ("Gate", fx.gate.is_some()),
            ("High pass", fx.high_pass.is_some()),
            ("Echo", fx.echo.is_some()),
            ("Reverb", fx.reverb.is_some()),
            ("Limiter", fx.limiter_db.is_some()),
            ("Stereo width", fx.width != 1.),
        ] {
            if on || !words.is_empty() {
                let status = if on { "" } else { " · off" };
                add(format!("@{name} (effect · {channel}{status})"), "fx effect");
            }
        }
    }
    if !words.is_empty() {
        for s in crate::producer::sample_catalog::RECORDINGS.iter() {
            if words.iter().all(|w| {
                "sample library".contains(*w)
                    || s.tags.contains(*w)
                    || s.id.contains(*w)
                    || s.name.to_lowercase().contains(*w)
            }) {
                add(
                    format!("@{} (sample · library ID {})", s.name, s.id),
                    s.tags,
                );
            }
        }
    }
    items.sort_by_key(|item| item.0);
    items.into_iter().take(100).map(|(_, s)| s).collect()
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
    choices: std::sync::Arc<Vec<String>>,
}

#[derive(Default)]
struct Suggestions {
    state: MenuState,
    items: std::sync::Arc<Vec<String>>,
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
                choices: std::sync::Arc::new(choices(project, filter)),
                ..Default::default()
            };
        }
        if state.dismissed {
            return Self::default();
        }
        let mut items = state.choices.clone();
        if filter.starts_with('/') {
            std::sync::Arc::make_mut(&mut items).retain(|s| {
                !s.starts_with('/')
                    || s == "/clear"
                    || (!a.busy() && (s != "/variations" || a.permission != Permission::ReadOnly))
            });
        }
        let n = items.len();
        if n == 0 {
            ui.data_mut(|d| d.insert_temp(key, state));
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
            .layout(Layout::top_down_justified(Align::Min))
            .show(|ui| {
                ui.set_width(input.rect.width().clamp(140., 340.));
                ScrollArea::vertical().max_height(170.).show(ui, |ui| {
                    for (i, item) in self.items.iter().enumerate() {
                        let display =
                            item.split_once(" (")
                                .map_or(item.clone(), |(name, detail)| {
                                    let descriptor = detail
                                        .trim_end_matches(')')
                                        .split(" · track ID")
                                        .next()
                                        .unwrap_or(detail);
                                    format!("{name}   ·   {descriptor}")
                                });
                        let hit = ui.add(
                            InkButton::selectable(i == self.state.index, title(display, 12.5))
                                .truncate(),
                        );
                        let hit = if item.starts_with('$')
                            && let Some(skill) =
                                TASKS.iter().chain(STYLES).find(|g| g.token() == *item)
                        {
                            hit.on_hover_text(skill.when)
                        } else {
                            hit.on_hover_text(item)
                        };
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
    assert_eq!(query("/co", 3), Some(0..3));
    assert_eq!(choices(&Project::default(), "/co"), ["/compare"]);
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
    quick_insert(ui, a, selection);
    let right = if a.connection.is_some() { 66. } else { 100. };
    let width = (ui.available_width() - right - 4.).clamp(40., 288.);
    picker::model_button(ui, a, width, open_model);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if a.busy() {
            return;
        }
        let pending = a.inputs.pending();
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
            let allowed = !pending
                && !a.prompt.trim().is_empty()
                && (!a.active_skills().clip_only || has_target);
            let hint = if a.needs_review() || !a.inputs.files.is_empty() {
                "Review & send"
            } else if a.audio {
                "Send with audio"
            } else {
                shortcut!("Send · ", "Enter")
            };
            let action = round_action(ui, false, allowed, hint);
            send = allowed && (action.clicked() || submit);
        }
        if !pending
            && tool(
                ui,
                Icon::Mic,
                "Dictate locally · Audio stays on this computer",
            )
            .clicked()
        {
            a.inputs.dictate(ui.ctx());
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
    // egui-winit translates the V press to Paste only for text. Its key-up
    // still reaches us when the clipboard contains an image.
    if active && !busy && !a.inputs.pending() {
        let key = id.with("text paste");
        if ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_)))) {
            ui.data_mut(|d| d.insert_temp(key, true));
        }
        if ui.input(|i| i.key_released(Key::V)) {
            let text = ui.data_mut(|d| d.remove_temp::<bool>(key)).unwrap_or(false);
            if !text && ui.input(|i| i.modifiers.command) {
                a.inputs.add(ui.ctx(), compose::Source::Clipboard);
            }
        }
    }
    if std::mem::take(&mut a.inputs.focus_end) {
        *focus = true;
        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(
                a.prompt.chars().count(),
            ))));
        state.store(ui.ctx(), id);
        ui.ctx().request_repaint();
    }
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
        // Old threads stored a sticky mode. Today's requests inherit only permissions.
        a.mode = if a.permission == Permission::ReadOnly {
            Mode::Ask
        } else {
            Mode::Edit
        };
        context_row(ui, &selection);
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
            a.inputs.strip(ui);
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
                        "Message Producer · @ mention, $ skill, / command"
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
    let over = ui.input(|i| {
        i.pointer
            .hover_pos()
            .or(i.pointer.latest_pos())
            .is_some_and(|p| shell.response.rect.contains(p))
    });
    if over {
        let dropped = ui.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        if !dropped.is_empty() {
            if busy || a.inputs.pending() {
                a.error = Some("Finish this request before attaching files.".into());
            } else {
                a.inputs.add(
                    ui.ctx(),
                    compose::Source::Drop(dropped.into_iter().filter_map(|f| f.path).collect()),
                );
            }
        }
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_stroke(
                shell.response.rect,
                12.,
                Stroke::new(1.5_f32, MINT),
                StrokeKind::Inside,
            );
        }
    }
    permissions(ui, a, selection.capture_permission);
    if send {
        a.request(Request {
            attachments: a.inputs.files.clone(),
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
fn multiword_mentions_and_skills_keep_their_targets() {
    let project = Project::demo();
    assert_eq!(query("try @round bass", 15), Some(4..15));
    assert!(
        choices(&project, "@reverb master")
            .iter()
            .any(|m| m.contains("Master"))
    );
    assert!(
        choices(&project, "@sample guitar")
            .iter()
            .any(|m| m.contains("library ID"))
    );
    let token = &choices(&project, "$sound")[0];
    assert_eq!(token, "$sound-design");
    assert!(query("$mix ", 5).is_none());
    assert_eq!(
        crate::producer::skills::requested("$groove $sound-design $mix $mix").count(),
        3
    );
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
