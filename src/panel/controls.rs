//! Account controls and the Producer composer.

use super::*;
fn quick_insert(ui: &mut Ui, a: &mut Producer, s: &ContextSelection<'_>) {
    let add = tool(ui, Icon::Attach, "Add files, a mention or your voice");
    Popup::menu(&add).gap(6.).show(|ui| insert_menu(ui, a, s));
    if s.capture_insert || s.capture_skills {
        Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
    }
}
/// What the microphone is for: words or sound.
fn voice(ui: &mut Ui, a: &mut Producer) {
    let row = |glyph, name: &str| {
        InkButton::new(name.to_owned())
            .leading(glyph, DIM)
            .min_size(vec2(0., 31.))
    };
    if ui
        .add(row(Icon::Mic, "Transcribe speech"))
        .on_hover_text(if crate::speech::ready() {
            "Your words go into the draft. The audio stays on this computer.".to_owned()
        } else {
            format!(
                "Your words go into the draft. The audio stays on this computer. The first use downloads a {} speech model.",
                crate::speech::DOWNLOAD
            )
        })
        .clicked()
    {
        a.inputs.dictate(ui.ctx());
    }
    if ui
        .add(row(Icon::AudioFile, "Record audio"))
        .on_hover_text(format!(
            "Hum, sing or play up to {} seconds. It is attached as a file.",
            crate::studio::RECORD_SECONDS
        ))
        .clicked()
    {
        a.inputs.record(ui.ctx());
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
        .on_hover_text("Images, audio, MP4 soundtracks, text or other files · Drop them here too")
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
    ui.add_enabled_ui(ready, |ui| voice(ui, a));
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
    pub plans: &'s picker::Plans,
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

fn sharing_status(ui: &mut Ui, a: &Producer) {
    let live = activity::status(a);
    let freshness = live.map(activity::freshness);
    let (info, hint) = if let Some(freshness) = &freshness {
        (
            freshness.as_str(),
            "Time since the last update. Stop ends the request without sending it again.",
        )
    } else if a.connection.is_none() {
        return;
    } else if a.audio {
        (
            "Shares mix, song and chat",
            "Sends the attached mix, song details and this thread’s recent messages to the provider you picked.",
        )
    } else if a.history.is_empty() {
        (
            "Shares song and message",
            "Sends track names, notes, lyrics, mix settings and your message to the provider you picked.",
        )
    } else {
        return;
    };
    let (r, hint_hit) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::hover());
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

/// A message typed while Producer works either steers this reply or waits for the next one.
fn running_actions(ui: &mut Ui, a: &mut Producer, submit: bool, selection: &ContextSelection<'_>) {
    let elapsed = a.started.map_or(0, |t| t.elapsed().as_secs());
    let question = a.question().is_some();
    let live = activity::status(a);
    let time = format!("{}:{:02}", elapsed / 60, elapsed % 60);
    let (r, _) = ui.allocate_exact_size(vec2(54., 30.), Sense::hover());
    let dot = r.left_center() + vec2(5., 0.);
    if let Some(live) = live {
        activity::signal(ui, dot, 3., live);
    } else {
        ui.painter().circle_filled(dot, 3., DIM);
    }
    let font = FontId::proportional(12.);
    anchored_text(
        ui.painter(),
        dot + vec2(11., 0.),
        Align::Min,
        &time,
        font,
        DIM,
    );
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if round_action(ui, true, true, "Stop").clicked() {
            a.cancel();
            return;
        }
        if !a.sending || a.prompt.trim().is_empty() {
            return;
        }
        ui.spacing_mut().button_padding.x = 7.;
        let later = submit && ui.input(|i| i.modifiers.command);
        let now = submit && !later;
        if question {
            let answer = InkButton::new(title("Answer", 12.).color(MINT));
            if ui.add(answer).clicked() || submit {
                let text = std::mem::take(&mut a.prompt);
                a.answer(&text);
            }
            return;
        }
        let steer = a.can_steer();
        if steer {
            let hint = if a.provider == Provider::Google {
                "Enter · Interrupts Gemini and continues on the same draft. This uses another prompt."
            } else {
                "Enter · Producer reads this while it works and adjusts the same reply."
            };
            let hit = ui
                .add(InkButton::new(title("Tell it now", 12.).color(MINT)))
                .on_hover_text(hint);
            if hit.clicked() || now {
                a.steer(selection.snapshot());
                return;
            }
        }
        let room = a.followups.len() < MAX_DRAFTS;
        let ink = if steer { DIM } else { MINT };
        let hint = if steer {
            shortcut!("", "Enter", " · Sends by itself after this reply.")
        } else {
            "Enter · Sends by itself after this reply."
        };
        let next = ui
            .add_enabled(room, InkButton::new(title("Up next", 12.).color(ink)))
            .on_hover_text(hint)
            .on_disabled_hover_text("Eight messages are waiting already.");
        if room && (next.clicked() || later || (now && !steer)) {
            a.enqueue_followup(selection.snapshot());
        }
    });
}

const COMMANDS: [(&str, &str); 7] = [
    ("/new", "Start a new thread"),
    ("/model", "Choose the model for this thread"),
    ("/plan", "Agree on a plan before anything changes"),
    ("/explain", "Explain this song in plain words"),
    ("/variations", "Two alternatives, with the original kept"),
    ("/compare", "Compare this mix with the other versions"),
    ("/clear", "Empty the message box"),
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
        let own = skills::personal()
            .iter()
            .map(|g| g.token().replacen('$', "/", 1));
        return COMMANDS
            .iter()
            .map(|(s, _)| s.to_string())
            .chain(own)
            .filter(|s| s.starts_with(filter))
            .collect();
    }
    let needle = filter[1..].to_lowercase();
    if filter.starts_with('$') {
        return skills::all()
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
            std::sync::Arc::make_mut(&mut items)
                .retain(|s| !s.starts_with('/') || s == "/clear" || !a.busy());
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
                            && let Some(skill) = skills::all().find(|g| g.token() == *item)
                        {
                            hit.on_hover_text(skill.when)
                        } else {
                            let about = COMMANDS.iter().find(|(c, _)| c == item);
                            hit.on_hover_text(about.map_or(item.as_str(), |(_, about)| about))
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
                "/plan" => a.prompt.insert_str(0, "Plan this with me first and change nothing until I agree: "),
                "/explain" => a.prompt.insert_str(0, "Explain this song in plain words: what each track does, how it is put together and what to listen for. "),
                "/variations" => {
                    a.mode = Mode::Edit;
                    a.prompt.insert_str(0,"Keep the original safe and make two named alternatives for ");
                }
                "/compare" => a.prompt.insert_str(0,"Compare the current mix with the other versions and explain what to listen for. "),
                // A skill of the musician's own, sent as written.
                own => a.prompt.insert_str(0, &format!("{own} ")),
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
    assert_eq!(choices(&Project::default(), "/pet"), ["/petty"]);
    assert_eq!(choices(&Project::default(), "$pet"), ["$petty"]);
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
    let can_send = a.connection.is_some();
    let width = (ui.available_width() - right - 4.).clamp(40., 288.);
    picker::model_button(ui, a, selection.plans, width, open_model);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if a.busy() {
            return;
        }
        let pending = a.inputs.pending();
        if a.checking_account() {
            ui.add(Spinner::new().size(14.))
                .on_hover_text("Checking your saved CLI session");
        } else if !can_send {
            if ui
                .add_sized(
                    [63., 29.],
                    InkButton::new(title("Sign in", 13.).color(BASE))
                        .fill(ACCENT.lerp_to_gamma(FG, 0.3))
                        .corner_radius(7.),
                )
                .on_hover_text(format!(
                    "Use your {} plan through its own app",
                    a.provider.title()
                ))
                .clicked()
            {
                a.sign_in(a.provider);
            }
        } else {
            let allowed = !pending
                && !a.prompt.trim().is_empty()
                && (!a.active_skills().clip_only || has_target);
            let hint = if a.audio {
                "Send with audio"
            } else {
                shortcut!("Send · ", "Enter")
            };
            let action = round_action(ui, false, allowed, hint);
            send = allowed && (action.clicked() || submit);
        }
        if !pending {
            let mic = tool(ui, Icon::Mic, "Transcribe speech or record audio");
            Popup::menu(&mic).gap(6.).show(|ui| {
                ui.set_width(190.);
                ui.spacing_mut().item_spacing.y = 2.;
                voice(ui, a);
            });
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
        // Old threads stored a sticky mode. Producer now tells a question from a request.
        a.mode = Mode::Edit;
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
            cards::waiting(ui, a);
            a.inputs
                .strip(ui, a.connection.as_ref().is_some_and(|c| c.audio));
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
                    let hint = if a.question().is_some() {
                        "Type your answer…"
                    } else if a.can_steer() {
                        "Tell Producer something while it works…"
                    } else if a.sending {
                        "Add what should happen next…"
                    } else if a.history.is_empty() {
                        "Describe the music you want, or ask anything"
                    } else {
                        "Ask for a change · @ for a track, / for commands"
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
    sharing_status(ui, a);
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
