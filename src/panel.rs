//! Coordinates Producer requests, thread state, and edits landing in the song as they are made.

use crate::{model::Project, skin::*, units};
use crate::{
    producer::{
        Proposal, Request, Skills,
        skills::{self, Guide, STYLES, TASKS},
    },
    providers::{Connected, Job, Output, Provider},
    studio::{shortcuts::Command, *},
};
use eframe::egui::*;
use std::time::Duration;

mod activity;
mod cards;
mod chart;
mod compose;
mod controls;
mod conversations;
mod ideas;
mod listen;
mod markdown;
mod picker;
pub(crate) mod remote;
mod settings;
#[cfg(test)]
mod thread_tests;
mod threads;
mod work;
use conversations::{Conversation, Library, Turn};
pub(crate) use listen::{CardKey, Wish};
pub(crate) use picker::{PlanLeft, model_name};
use serde::{Deserialize, Serialize};
pub(crate) use settings::{Account, Delay, Devices, Standing, StudioPrefs, WISHES};
use settings::{Preferences, Settings, slot};
use std::time::Instant;
pub(crate) use threads::{Archive, Brief, ThreadEdit};

const MAX_PROMPT_CHARS: usize = 4_000;
const MAX_DRAFTS: usize = 8;
/// How much of a thread a new conversation starts with. The newest exchanges come first.
const MEMORY_BYTES: usize = 48_000;

#[derive(Clone, Copy, Default, Serialize, Deserialize, Debug, PartialEq, Eq)]
enum Mode {
    #[default]
    Edit,
    Ask,
    Plan,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::Ask => "Ask",
            Self::Plan => "Plan",
        }
    }
}
#[derive(Default)]
pub struct Producer {
    producer_notes: String,
    commands: Vec<crate::producer::actions::Action>,
    pub(crate) audition_end: Option<f32>,
    /// Passages of this thread to compare by ear.
    pub(crate) listening: listen::Listening,
    provider: Provider,
    connection: Option<Connected>,
    accounts: [Option<Connected>; 3],
    job: Option<Job>,
    #[cfg(test)]
    fixture: Option<thread_tests::Requests>,
    sending: bool,
    prompt: String,
    inputs: compose::Inputs,
    ideas: Option<ideas::Ideas>,
    skills: Skills,
    history: Vec<Turn>,
    /// A finished reply that waits for the pointer or a recording before it lands.
    pending: Option<Proposal>,
    /// The song as sent with the message in progress.
    asked: Option<Project>,
    /// Edits of the message in progress that have not landed yet.
    draft: Option<Project>,
    landed: Option<threads::Landed>,
    /// The song before the newest edits landed, so the studio can show what moved.
    replaced: Option<Project>,
    mode: Mode,
    audio: bool,
    audio_beat: f32,
    error: Option<String>,
    /// Said after the musician stopped a request.
    note: Option<String>,
    sent: String,
    sent_context: String,
    started: Option<Instant>,
    prefs: Preferences,
    settings: Option<Settings>,
    history_start: usize,
    // Only the selected thread owns the flat list of its siblings.
    chats: Vec<Producer>,
    starred: bool,
    archived: bool,
    updated: u64,
    unread: bool,
    /// The song moved on since the current request started.
    outdated: bool,
    repo: Option<crate::versions::Repo>,
    /// Providers whose account just went away, for the other open songs.
    left: Vec<Provider>,
    followups: Vec<(String, crate::producer::MessageFocus)>,
    chain: Option<threads::Chain>,
    ready: bool,
    restored_model: Option<(String, Option<String>)>,
    chat_name: String,
    library: Library,
    current_origin: String,
    history_thread: Option<u64>,
    chat_id: u64,
    failed_prompt: Option<String>,
    demo_reply: bool,
    /// Someone asked for the Providers page.
    pub(crate) providers_wanted: bool,
    /// The model menu is open and shows what is left of each plan.
    plans_wanted: bool,
    /// A reply finished or needs an answer while nobody was looking.
    pub(crate) calls: bool,
    asked_before: bool,
    queue: Vec<String>,
}
impl Producer {
    fn active_skills(&self) -> Skills {
        Skills {
            clip_only: self.mode == Mode::Edit && self.skills.clip_only,
            ..self.skills
        }
    }
    fn can_restore(&self) -> bool {
        self.failed_prompt.is_some() && (self.prompt.is_empty() || self.queue.len() < MAX_DRAFTS)
    }
    fn restore_stopped(&mut self) {
        if !self.can_restore() {
            return;
        }
        if !self.prompt.is_empty() {
            self.queue.push(std::mem::take(&mut self.prompt));
        }
        self.prompt = self.failed_prompt.take().unwrap();
    }
    pub fn example(&mut self) {
        self.provider = Provider::Google;
        self.connection = Some(Connected {
            identity: "Google · Antigravity CLI".into(),
            model: "gemini-4-neon".into(),
            audio: true,
            models: vec![
                ("gemini-4-neon".into(), true),
                ("gemini-4-carbon".into(), true),
            ],
            effort: Some("high".into()),
            efforts: vec![(
                "gemini-4-neon".into(),
                vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
            )],
        });
        self.history.push(Turn {
            work: Default::default(),
            mode: Mode::Ask,
            provider: Provider::OpenAI,
            worked_secs: Some(18),
            origin: "gpt-6.3-astra · high".into(),
            question: "How can the chorus feel wider without turning it up?".into(),
            answer: "**Keep the kick and bass centered.**\n\n1. Double the high keys on the last two beats of bar 8.\n2. Pan the doubles to `L60` and `R60`.\n3. Let the sides open up on the *downbeat*.".into(),
            shared: false,
        });
        self.chat_name = "Widen the chorus".into();
        self.prompt = "Try it. Keep the verse intimate.".into();
    }
    /// A finished request on a real song, with the steps it took.
    pub(crate) fn example_lyrics(&mut self) {
        use serde_json::json;
        self.example();
        self.prefs.studio.expand_work = std::env::var_os("VIBE_STEPS").is_some();
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.prompt.clear();
        self.chat_name = "Fit the verse".into();
        let rows = [
            (
                "Read the arrangement",
                json!({"get":"outline"}),
                json!({"tracks":12,"key":"F minor"}),
            ),
            (
                "Listened to bars 1–8",
                json!({"get":"listen","from":0,"to":32}),
                json!({"seconds":20}),
            ),
            (
                "Leave the last light on · Timed 5 words",
                json!({"op":"lyric_time","cue":1}),
                json!(null),
            ),
            (
                "I’m two streets from the door · Timed 6 words",
                json!({"op":"lyric_time","cue":2}),
                json!(null),
            ),
            (
                "Every window knows this song · Timed 5 words",
                json!({"op":"lyric_time","cue":3}),
                json!(null),
            ),
            (
                "We don’t sleep anymore · Timed 4 words",
                json!({"op":"lyric_time","cue":4}),
                json!(null),
            ),
            (
                "Set Sunbeam to −3 dB while you sing",
                json!({"op":"mix","track":0}),
                json!(null),
            ),
            ("Checked the draft", json!(null), json!("No clipping")),
        ]
        .map(|(label, args, result)| crate::providers::work::Row {
            label: label.into(),
            args,
            result,
            ms: 640,
            ..Default::default()
        });
        self.history.push(Turn {
            work: conversations::Work {
                rows: rows.into(),
                ..Default::default()
            },
            mode: Mode::Edit,
            provider: Provider::Google,
            worked_secs: Some(41),
            origin: "gemini-4-neon · high".into(),
            question: "Fit these lyrics to this track. Leave room before each line for a breath.".into(),
            answer: "Each line enters on the downbeat and lands before the guitar answers, with a beat and a half to breathe. I leaned on the first syllable of “window” so it doesn’t rush, and tucked the pluck 3 dB under your voice.\n\nOpen the teleprompter and sing it over the loop.".into(),
            shared: false,
        });
        self.prompt = "Now write a hook that answers it".into();
    }
    /// A reply that changed most of a song.
    pub(crate) fn example_reply(&mut self, song: &Project) {
        self.example_lyrics();
        let work = &mut self.history[0].work;
        work.applied(&Project::default(), song, 1);
        work.summary =
            Some("Tracks 13 · Clips 85 · Notes 4454 · Tempo 100 → 89 BPM · Cues 0 → 12".into());
        self.prompt.clear();
    }
    pub(crate) fn example_auto(&mut self) {
        self.example();
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.chat_name = "Open up the chorus".into();
    }
    pub(crate) fn example_title(&mut self, title: &str) {
        self.chat_name = title.into();
    }
    pub fn example_busy(&mut self) {
        self.example();
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.demo_reply = true;
        self.chat_name = "Second verse groove".into();
        self.sent = "Bring the drums in later.".into();
        self.current_origin = self.route();
        self.sending = true;
        self.started = Instant::now().checked_sub(Duration::from_secs(16));
        self.prompt.clear();
    }
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some() || self.sending
    }
    fn pinned(&self) -> bool {
        self.busy() || self.pending.is_some()
    }
    pub(crate) fn clear_project(&mut self) {
        self.job = None;
        self.sending = false;
        self.sent.clear();
        self.sent_context.clear();
        self.repo = None;
        self.chats.clear();
        self.reset_thread();
    }
    fn reset_thread(&mut self) {
        self.history_start = 0;
        self.inputs = Default::default();
        self.chat_id = threads::next_id();
        self.history_thread = None;
        self.ideas = None;
        self.followups.clear();
        self.starred = false;
        self.archived = false;
        self.updated = threads::now();
        self.unread = false;
        self.outdated = false;
        self.chain = None;
        self.ready = false;
        self.demo_reply = false;
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.pending = None;
        self.prompt.clear();
        self.sent_context.clear();
        self.chat_name.clear();
        self.queue.clear();
        self.skills.clip_only = false;
        self.error = None;
        self.note = None;
        self.audio = false;
        self.failed_prompt = None;
        self.listening = Default::default();
        self.library.reset();
    }
    pub fn invalidate(&mut self) {
        self.expire();
        for a in &mut self.chats {
            a.expire();
        }
    }
    fn expire(&mut self) {
        self.ideas = None;
        // What it does next still lands, combined with what changed.
        self.outdated |= self.sending || self.pending.is_some() || self.ready;
    }
    /// This thread as the provider's client knows it, with the replies so far.
    fn conversation(&mut self) -> Option<crate::providers::Conversation> {
        let thread = self
            .history_thread
            .get_or_insert_with(|| crate::model::ObjectId::new().0);
        Some((*thread, self.history.len()))
    }
    /// Has the provider's client open before the next message. Sends nothing.
    fn ready_client(&mut self) {
        let captured = cfg!(test) || std::env::var_os("VIBE_SCREENSHOT").is_some();
        if self.connection.is_some() && !self.sending && !captured {
            let next = self.conversation();
            crate::providers::warm(self.provider, self.prefs.studio.web_research, next);
        }
    }
    fn lead(&mut self, request: Request) {
        #[cfg(test)]
        if let Some(mock) = &self.fixture {
            let (job, reply) = Job::fixture();
            assert!(mock.send((request, reply)).is_ok());
            self.job = Some(job);
            return;
        }
        self.job = Some(Job::with_options(
            self.provider,
            Some(request),
            self.connection.clone(),
            crate::producer::Options {
                listen: self.prefs.studio.producer_listen,
                web: self.prefs.studio.web_research,
                online: self.prefs.studio.web_research,
                notes: self.producer_notes.clone(),
                wishes: self.prefs.wishes.trim().to_owned(),
                repo: self.repo.clone(),
                ..Default::default()
            },
        ));
    }
    fn submit(&mut self, mut request: Request, context_label: String) {
        self.error = None;
        self.note = None;
        self.failed_prompt = None;
        if self.connection.is_none() {
            self.error = Some("Reconnect before sending.".into());
            return;
        }
        self.outdated = false;
        self.ready = false;
        self.chain = Some(self.chain_for(&request));
        self.sent_context = if context_label.is_empty() {
            crate::producer::focus_label(
                &request.project,
                &request.focus,
                request.track,
                request.clip,
            )
        } else {
            context_label
        };
        let started = Instant::now();
        // Without earlier messages it starts a conversation of its own.
        request.conversation = self
            .conversation()
            .filter(|(_, turns)| *turns == 0 || !request.history.is_empty());
        if !request.attachments.is_empty() {
            self.inputs.sent = std::mem::take(&mut self.inputs.files);
        }
        self.asked = Some(request.project.clone());
        self.draft = None;
        self.lead(request);
        self.sent = std::mem::take(&mut self.prompt);
        self.current_origin = self.route();
        self.audio = false;
        self.sending = true;
        self.started = Some(started);
    }
    fn request(&mut self, request: Request) {
        self.request_with_label(request, String::new());
    }
    fn request_with_label(&mut self, mut request: Request, context_label: String) {
        if self.pinned() || self.connection.is_none() || request.prompt.trim().is_empty() {
            return;
        }
        request.history = self
            .recent_history()
            .iter()
            .map(|t| (t.question.clone(), t.answer.clone()))
            .collect();
        if self.mode == Mode::Plan {
            request.prompt = format!(
                "Make a concise production plan for this goal. Give a numbered sequence of musical changes with bar positions, priorities, and an A/B listening check. No edits yet.\n{}",
                request.prompt
            );
        }
        self.error = None;
        // Sending is the musician's word that this may be shared.
        self.submit(request, context_label)
    }
    fn recent_history(&self) -> &[Turn] {
        let n = self.history.len();
        let from = self.history_start.min(n);
        let mut room = MEMORY_BYTES;
        let kept = self.history[from..]
            .iter()
            .rev()
            .take_while(|t| {
                let size = t.question.len() + t.answer.len();
                let fits = size <= room;
                room = room.saturating_sub(size);
                fits
            })
            .count();
        // The last exchange always goes along, however long it is.
        &self.history[n - kept.max(1).min(n - from)..]
    }
    /// What Producer waits to hear.
    fn question(&self) -> Option<crate::producer::board::Question> {
        self.job.as_ref().and_then(|j| j.board().question())
    }
    /// The next place a reply wants to show in this song, and when its message
    /// was sent.
    pub(crate) fn take_guide(&self) -> Option<(crate::producer::board::Guiding, Option<Instant>)> {
        let threads = std::iter::once(self).chain(&self.chats);
        threads
            .filter_map(|a| Some((a.job.as_ref()?.board().take_guide()?, a.started)))
            // Takes every one, and only the latest is shown.
            .fold(None, |_, latest| Some(latest))
    }
    fn answer(&mut self, text: &str) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.board().answer(text.trim()))
    }
    fn answer_thread(&mut self, id: u64, text: &str) -> bool {
        if self.chat_id == id {
            return self.answer(text);
        }
        let mut others = self.chats.iter_mut();
        others
            .find(|a| a.chat_id == id)
            .is_some_and(|a| a.answer(text))
    }
    /// The parent of the first applied edit is the thread's untouched starting mix.
    pub(crate) fn thread_start(&self, history: &crate::versions::Timeline) -> Option<String> {
        let id = format!("{:016x}", self.history_thread?);
        history
            .rows
            .iter()
            .rev()
            .find_map(|(_, cp)| match &cp.author {
                crate::versions::Author::Producer { thread, .. } if *thread == id => {
                    cp.parents.first().cloned()
                }
                _ => None,
            })
    }
    /// Who a version from this thread's current turn belongs to.
    fn author(&mut self, turn: u64) -> crate::versions::Author {
        let title = conversations::caption(
            &self.chat_name,
            &self.history,
            if self.sending {
                &self.sent
            } else {
                &self.prompt
            },
        )
        .chars()
        .take(100)
        .collect();
        crate::versions::Author::Producer {
            thread: format!(
                "{:016x}",
                self.history_thread
                    .get_or_insert_with(|| crate::model::ObjectId::new().0)
            ),
            model: self
                .connection
                .as_ref()
                .map_or_else(|| self.route(), |c| c.model.clone()),
            title,
            turn: format!("{turn:016x}"),
        }
    }
    fn route(&self) -> String {
        let Some(c) = &self.connection else {
            return self.provider.title().into();
        };
        if let Some(level) = &c.effort {
            format!("{} · {level}", c.model)
        } else {
            c.model.clone()
        }
    }
    fn recovery_prompt(&self) -> String {
        let mut prompt = self.sent.clone();
        if let Some(job) = &self.job {
            for (s, _, _) in job.steering_updates() {
                prompt.push_str("\n\n");
                prompt.push_str(&s);
            }
        }
        prompt
    }
    fn fail(&mut self, mut msg: String) {
        if self.sending {
            self.sent = self.recovery_prompt();
            self.sent_context.clear();
            self.inputs.files.append(&mut self.inputs.sent);
            if self.prompt.is_empty() {
                self.prompt = std::mem::take(&mut self.sent)
            } else {
                self.failed_prompt = Some(std::mem::take(&mut self.sent))
            }
        }
        if self.landed.is_some() {
            msg.push_str(" The edits it already made are in the song. Undo takes them back.");
        }
        self.chain = None;
        self.ready = false;
        self.note = None;
        self.error = Some(msg);
        self.sending = false;
        self.job = None;
        self.draft = None;
        self.ready_client();
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        ctx.request_repaint_after(Duration::from_millis(70));
        let asks = job.board().question().is_some();
        self.calls |= asks && !self.asked_before;
        self.asked_before = asks;
        if let Some(draft) = job.draft() {
            self.draft = Some(draft);
        }
        match job.result.try_recv() {
            // Accounts are checked by their own jobs, never by a thread's.
            Ok(Ok(Output::Connected(_) | Output::SignedOut)) => {}
            Ok(Ok(Output::Reply(mut reply))) => {
                let attachments = self.inputs.sent.drain(..).map(|f| f.name).collect();
                let mut boundaries = vec![];
                let mut contexts = vec![std::mem::take(&mut self.sent_context)];
                for (text, status, context) in job.steering_updates() {
                    if status == "Steered" {
                        boundaries.push(self.sent.len());
                        contexts.push(context);
                        self.sent.push_str("\n\n");
                        self.sent.push_str(&text);
                    }
                }
                if contexts.iter().all(String::is_empty) {
                    contexts.clear();
                }
                let generated = conversations::extract_title(&mut reply.message);
                let listen = listen::take_cards(&mut reply.actions);
                if self.history.is_empty() && self.chat_name.trim().is_empty() {
                    self.chat_name =
                        generated.unwrap_or_else(|| conversations::short_title(&self.sent));
                }
                for (text, selection) in job.unsent() {
                    // Too late for this reply, so it becomes the next message.
                    self.followups.push((text, selection));
                }
                self.history.push(Turn {
                    work: conversations::Work {
                        boundaries,
                        contexts,
                        attachments,
                        rows: job.rows(true),
                        checks: reply.checks.clone(),
                        plan: job.board().steps(),
                        listen,
                        steps: job
                            .milestones()
                            .into_iter()
                            .map(|(stage, d)| format!("{}s · {stage}", d.as_secs()))
                            .collect(),
                        ..Default::default()
                    },
                    question: std::mem::take(&mut self.sent),
                    answer: reply.message.clone(),
                    worked_secs: self.started.take().map(|t| job.worked_since(t).as_secs()),
                    origin: std::mem::take(&mut self.current_origin),
                    mode: self.mode,
                    provider: self.provider,
                    shared: false,
                });
                if let Some(notes) = reply.notes.clone() {
                    self.producer_notes = notes;
                }
                if (!reply.changes.is_empty() || !reply.actions.is_empty())
                    && self.mode == Mode::Edit
                {
                    self.pending = Some(reply);
                } else {
                    self.commands
                        .extend(reply.actions.into_iter().filter(|a| a.read_only()));
                }
                self.ready = true;
                self.advance_queue();
            }
            Ok(Err(e)) => self.fail(format!("{e:#}")),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.fail("Provider disconnected.".into())
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
        }
        self.job = None;
        self.draft = None;
        self.sending = false;
        self.remember();
    }
    fn advance_queue(&mut self) {
        if self.prompt.is_empty() && !self.queue.is_empty() {
            self.prompt = self.queue.remove(0);
        }
    }
    fn switch_route(&mut self, p: Provider) {
        if p != self.provider {
            self.accounts[slot(self.provider)] = self.connection.take();
            self.connection = self.accounts[slot(p)].take();
            self.provider = p;
        }
    }
    #[cfg(test)]
    fn change_provider(&mut self, p: Provider) {
        if p != self.provider && !self.pinned() {
            self.switch_route(p);
            self.error = None;
            self.audio = false;
            self.resume();
            self.remember();
        }
    }
    fn cancel(&mut self) {
        self.fail("Stopped. Sent data cannot be recalled.".into());
        // Stopping is not a failure. It is said, not warned about.
        self.note = self.error.take();
    }
}
fn guide_picker(ui: &mut Ui, title: &str, entries: &[Guide], chosen: &mut Option<usize>) {
    let entry = chosen.and_then(|i| entries.get(i));
    let value = entry.map_or("Automatic", |g| g.title);
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
    let p = ui.painter();
    let open = Popup::is_id_open(
        ui.ctx(),
        containers::menu::SubMenu::id_from_widget_id(hit.id),
    );
    let r = quiet_face(p, r, &hit, open);
    anchored_text(
        p,
        r.left_center() + vec2(8., 0.),
        Align::Min,
        title,
        bold(13.),
        DIM,
    );
    let at = r.left_center() + vec2(66., 0.);
    let mut job = text::LayoutJob::simple_singleline(value.into(), bold(13.), FG);
    job.wrap = text::TextWrapping::truncate_at_width((r.width() - 92.).max(1.));
    let g = p.layout_job(job);
    p.galley(ink_origin(&g, at, Align::Min), g, FG);
    let c = r.right_center() - vec2(10., 0.);
    p.add(Shape::line(
        vec![c - vec2(2., 4.), c + vec2(2., 0.), c + vec2(-2., 4.)],
        Stroke::new(1.9_f32, DIM),
    ));
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            ui.is_enabled(),
            format!("{title} {value}"),
        )
    });
    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
    containers::menu::SubMenu::new().show(ui, &hit, |ui| {
        if ui.ink_selectable(chosen.is_none(), "Automatic").clicked() {
            *chosen = None;
            ui.close()
        }
        for (i, g) in entries.iter().enumerate() {
            if ui
                .ink_selectable(*chosen == Some(i), g.title)
                .on_hover_text(g.advice)
                .clicked()
            {
                *chosen = Some(i);
                ui.close()
            }
        }
    });
}

fn skills_menu(ui: &mut Ui, a: &mut Producer, clip: Option<&str>, locked: bool, guides: &[Guide]) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(19., 19.), Sense::hover());
        icon(ui.painter(), r.center(), Icon::Brain, ACCENT);
        ui.label(title("Producer skills", 16.));
    });
    ui.set_width(254.);
    label(
        ui,
        "Producer picks the skills each request needs. Pin a focus or style to always include it.",
    );
    ui.separator();
    guide_picker(ui, "Focus", TASKS, &mut a.skills.focus);
    guide_picker(ui, "Style", STYLES, &mut a.skills.style);
    ui.separator();
    ui.add_enabled(
        a.mode == Mode::Edit && (clip.is_some() || locked),
        switch(&mut a.skills.clip_only, "Edit selected clip only", ACCENT),
    )
    .on_hover_text(
        "Restrict edits to the notes of the selected MIDI clip. Project context is still shared.",
    );
    if !guides.is_empty() {
        ui.separator();
        ui.label(title("Always included", 13.));
        for g in guides {
            ui.label(RichText::new(g.title).color(MINT))
                .on_hover_text(g.advice);
        }
    }
    ui.separator();
    if ui.ink_button("Unpin all").clicked() {
        a.skills = Skills::default();
        ui.close()
    }
}

fn queued_prompts(ui: &mut Ui, a: &mut Producer, focus: &mut bool) {
    if !a.queue.is_empty() {
        let mut use_draft = None;
        let mut delete = None;
        ui.label(title("Saved drafts", 13.));
        for (i, s) in a.queue.iter().enumerate() {
            ui.horizontal(|ui| {
                if tool(ui, Icon::Trash, "Remove draft").clicked() {
                    delete = Some(i)
                }
                if ui
                    .add_enabled(!a.pinned(), InkButton::new(s).truncate())
                    .on_hover_text(s)
                    .clicked()
                {
                    use_draft = Some(i)
                }
            });
        }
        if let Some(i) = delete {
            a.queue.remove(i);
        }
        if let Some(i) = use_draft {
            std::mem::swap(&mut a.prompt, &mut a.queue[i]);
            if a.queue[i].is_empty() {
                a.queue.remove(i);
            }
            *focus = true;
        }
    }
}

fn request_error(ui: &mut Ui, a: &mut Producer) {
    if let Some(message) = a.error.as_ref().or(a.note.as_ref()) {
        ui.colored_label(if a.error.is_some() { AMBER } else { DIM }, message);
        if a.failed_prompt.is_some() {
            let room = a.can_restore();
            if ui
                .add_enabled(room, InkButton::new("Restore stopped request"))
                .clicked()
            {
                a.restore_stopped();
            }
            if !room {
                label(
                    ui,
                    "Clear the composer or remove one queued draft to restore.",
                );
            }
        }
        if a.connection.is_none() && ui.ink_button("Open Providers…").clicked() {
            a.providers_wanted = true;
        }
    }
}

/// Space between the Producer panel's edge and its contents.
pub(crate) const CONSOLE: Vec2 = vec2(15., 12.);
/// How far messages fade where the conversation continues out of view.
const FADE: f32 = 32.;

fn composer_height(a: &Producer) -> f32 {
    const RUNNING: f32 = 134.;
    const IDLE: f32 = 146.;
    const ATTACHMENTS: f32 = 34.;
    let waiting = if a.followups.is_empty() {
        0.
    } else {
        let rows: f32 = a
            .followups
            .iter()
            .take(3)
            .map(|(_, f)| if f.label.is_empty() { 32. } else { 48. })
            .sum();
        24. + rows + if a.followups.len() > 3 { 20. } else { 0. }
    };
    waiting
        + if a.busy() {
            RUNNING
        } else if a.audio || a.active_skills().clip_only {
            IDLE + a.inputs.height() + ATTACHMENTS
        } else {
            IDLE + a.inputs.height()
        }
}

impl Studio {
    pub fn producer_ui(&mut self, ui: &mut Ui) {
        if self.thread_browser(ui) {
            return;
        }
        let capture_skills = self.capture_target("skills");
        let capture_model = self.capture_target("models");
        let capture_insert = self.capture_target("insert");
        let capture_threads = self.capture_target("chats");
        let mut revert = None;
        let mut browse = false;
        let mut toggle_column = false;
        let mut show_history = false;
        let mut new_thread = false;
        let mut offered = false;
        let plans = self.plans();
        let screen = self.screen_line();
        let heard = self.compared_card();
        let a = &mut self.producer;

        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.label(title("Producer", 16.));
            trailing(ui, |ui| {
                if tool(ui, Icon::Close, "Hide Producer").clicked() {
                    self.show_producer = false;
                }
                new_thread =
                    tool(ui, Icon::NewChat, &Command::NewThread.tip("New thread", a)).clicked();
                let threads = ui.add(
                    InkButton::new(title("Threads", 13.).color(DIM)).frame_when_inactive(false),
                );
                let mut hint = Command::Threads.tip("Browse all threads", a);
                if let Some(state) = a.indicator() {
                    let (at, _) = ui.allocate_exact_size(vec2(10., 30.), Sense::hover());
                    state.paint(ui.painter(), at.center());
                    hint += &format!("\nOne {}", state.name());
                }
                browse = threads.on_hover_text(hint).clicked();
            });
        });
        // Lay out the pencil first. Even a tiny overrun here feeds into the
        // resizable side panel's saved width on every repaint.
        ui.allocate_ui_with_layout(vec2(w, 30.), Layout::left_to_right(Align::Center), |ui| {
            trailing(ui, |ui| {
                let chats = tool(ui, Icon::More, "Rename, pin or manage threads");
                show_history = tool(
                    ui,
                    Icon::History,
                    &Command::History.tip("Project history", a),
                )
                .clicked();
                toggle_column = tool(
                    ui,
                    Icon::ThreadColumn,
                    &Command::Sidebar.tip("Toggle thread column", a),
                )
                .clicked();
                let name = if !a.chat_name.trim().is_empty() {
                    a.chat_name.as_str()
                } else if self.project.name.trim().is_empty() {
                    "Untitled"
                } else {
                    self.project.name.as_str()
                };
                let (row, details) =
                    ui.allocate_exact_size(vec2(ui.available_width().max(1.), 30.), Sense::click());
                let face = quiet_face(ui.painter(), row, &details, false);
                let text = RichText::new(name).size(13.).color(FG);
                let label = WidgetText::from(text).into_galley(
                    ui,
                    Some(TextWrapMode::Truncate),
                    (row.width() - 27.).max(1.),
                    TextStyle::Body,
                );
                icon(
                    ui.painter(),
                    face.left_center() + vec2(9., 0.),
                    Icon::Producer,
                    DIM,
                );
                ui.painter().galley(
                    ink_origin(&label, face.left_center() + vec2(25., 0.), Align::Min),
                    label,
                    FG,
                );
                let details = details
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(name);
                browse |= details
                    .on_hover_text(Command::Threads.tip("Browse all threads", a))
                    .clicked();
                Popup::menu(&chats)
                    .gap(4.)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| a.thread_picker(ui));
                if capture_threads {
                    Popup::open_id(ui.ctx(), Popup::default_response_id(&chats));
                }
            });
        });
        ui.separator();
        let reserve = composer_height(a);
        let stick = ui.id().with(("latest message", a.chat_id));
        let h = (ui.available_height() - reserve).max(42.);
        let chat = ScrollArea::vertical()
            .id_salt(("producer_chat", a.chat_id))
            .auto_shrink([false, false])
            .max_height(h)
            .stick_to_bottom(
                !a.history.is_empty() || a.pinned() || a.error.is_some() || a.note.is_some(),
            );
        let chat = list(ui, chat, |ui| {
            if a.history.is_empty() && a.error.is_none() && a.note.is_none() && !a.pinned() {
                let gap = (h * 0.06).clamp(1., 32.);
                ui.add_space(gap);
                let room = h - gap - 14.;
                self.focus_prompt |=
                    a.session_ideas(ui, &self.project, self.track, self.clip, self.note, room);
            }

            if a.transcript(ui, &self.project, &self.history, heard, &mut revert) {
                self.focus_prompt = true;
            }
            if a.sending {
                conversations::user_message(
                    ui,
                    &a.sent,
                    a.inputs.sent.iter().map(|f| f.name.as_str()),
                    &a.sent_context,
                );
                if let Some(job) = &a.job {
                    for (text, state, context) in job.steering_updates() {
                        conversations::steer_message(ui, &text, state, &context);
                    }
                }
            }
            if a.busy() {
                activity::show(ui, a);
            }
            queued_prompts(ui, a, &mut self.focus_prompt);
            request_error(ui, a);
            if ui
                .data_mut(|d| d.remove_temp::<bool>(stick))
                .unwrap_or(false)
            {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
            // The last message ends clear of the edge.
            ui.add_space(14.);
        });
        // Scrolled content draws slightly past the view, so the fades reach as far.
        let view = chat
            .inner_rect
            .with_max_x(chat.inner_rect.left() + w)
            .expand(ui.visuals().clip_rect_margin);
        let above = chat.state.offset.y;
        let below = chat.content_size.y - chat.inner_rect.height() - above;
        let console = ui.max_rect().expand2(CONSOLE);
        for (edge, hidden) in [(Align::Min, above), (Align::Max, below)] {
            let band = if edge == Align::Max {
                view.with_min_y(view.bottom() - FADE)
            } else {
                view.with_max_y(view.top() + FADE)
            };
            console_fade(ui.painter(), console, PANEL, band, edge, hidden / FADE);
        }
        if below > 80. {
            let rect = Rect::from_center_size(
                chat.inner_rect.center_bottom() - vec2(0., 18.),
                vec2(114., 28.),
            );
            if ui
                .place(
                    rect,
                    InkButton::new(title("Jump to latest", 12.)).fill(RAISED),
                )
                .clicked()
            {
                ui.data_mut(|d| d.insert_temp(stick, true));
                ui.ctx().request_repaint();
            }
        }
        if let Some(what) = self.guide.offered() {
            let what = format!("Show me · {what}");
            offered = ui
                .add(InkButton::new(what).leading(Icon::Producer, FG).truncate())
                .clicked();
        }
        controls::composer(
            ui,
            a,
            controls::ContextSelection {
                clips: &self.clips_selected,
                notes: &self.notes_selected,
                range: self.selected_range,
                project: &self.project,
                track: self.track,
                clip: self.clip,
                note: self.note,
                beat: self.beat,
                screen: &screen,
                capture_skills,
                capture_model,
                capture_insert,
                plans: &plans,
            },
            &mut self.focus_prompt,
            &mut new_thread,
        );
        if let Some((turn, prompt)) = a.listening.ratings.take() {
            let skills = a.active_skills();
            a.send_ratings(
                turn,
                Request {
                    attachments: vec![],
                    focus: Default::default(),
                    project: self.project.clone(),
                    track: self.track,
                    clip: self.clip,
                    note: None,
                    beat: self.beat,
                    screen,
                    skills,
                    audio: false,
                    ask: a.mode != Mode::Edit,
                    prompt,
                    history: vec![],
                    conversation: None,
                },
            );
        }
        a.remember();
        let wishes = std::mem::take(&mut a.listening.wishes);
        if std::mem::take(&mut a.plans_wanted) {
            self.ask_plans(ui.ctx());
        }
        if offered {
            let ctx = ui.ctx().clone();
            self.show_offer(&ctx);
        }
        if browse {
            self.open_threads();
        }
        if show_history {
            self.history.versions.open = true;
            self.history.versions.refresh();
        }
        if toggle_column {
            self.toggle_sidebar();
        }
        if new_thread {
            self.queue(Action::NewThread(self.project_index()));
        }
        if let Some(id) = revert {
            self.queue(Action::Revert(id));
        }
        for wish in wishes {
            self.compare_by_ear(wish);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;
    use eframe::App;
    #[test]
    fn sending_is_enough_whoever_wrote_the_history() {
        let mut a = Producer::default();
        a.example();
        a.accounts[slot(Provider::OpenAI)] = Some(Connected {
            model: "other".into(),
            ..Default::default()
        });
        a.audio = true;
        a.change_provider(Provider::OpenAI);
        assert_eq!(a.connection.as_ref().unwrap().model, "other");
        assert!(
            !a.audio,
            "an attached mix never follows to another provider"
        );
        a.change_provider(Provider::Google);
        a.mode = Mode::Plan;
        let (tx, rx) = std::sync::mpsc::channel();
        a.fixture = Some(tx);
        a.request(Request {
            attachments: vec![],
            focus: Default::default(),
            project: Project::default(),
            track: 0,
            clip: None,
            note: None,
            beat: 0.,
            screen: String::new(),
            ask: true,
            audio: false,
            history: vec![],
            conversation: None,
            prompt: a.prompt.clone(),
            skills: Skills::default(),
        });
        // The chat came from OpenAI and goes along to Google at once.
        assert_eq!(a.history[0].provider, Provider::OpenAI);
        let sent = rx.try_recv().unwrap().0;
        assert_eq!(sent.history.len(), 1);
        assert!(sent.prompt.contains("production plan"));
        assert!(a.sending && a.error.is_none());
    }
    #[test]
    fn locked_edits_do_not_restrict_ask_or_plan() {
        let mut a = Producer::default();
        a.skills.clip_only = true;
        for mode in [Mode::Ask, Mode::Plan, Mode::Edit] {
            a.mode = mode;
            assert_eq!(a.active_skills().clip_only, mode == Mode::Edit);
        }
    }
    #[test]
    fn stopping_preserves_both_drafts_and_does_not_send_the_queue() {
        let mut a = Producer {
            sending: true,
            sent: "previous".into(),
            prompt: "editing".into(),
            queue: vec!["queued".into()],
            ..Default::default()
        };
        a.cancel();
        assert_eq!(a.prompt, "editing");
        assert_eq!(a.failed_prompt.as_deref(), Some("previous"));
        assert!(!a.busy() && a.queue.len() == 1);
        a.queue.resize(MAX_DRAFTS, "later".into());
        a.restore_stopped();
        assert_eq!(a.prompt, "editing");
        assert_eq!(a.queue.len(), MAX_DRAFTS);
        a.queue.pop();
        a.restore_stopped();
        assert_eq!(a.prompt, "previous");
        assert_eq!(a.queue.last().unwrap(), "editing");
        assert!(a.failed_prompt.is_none());
    }
    #[test]
    fn stopping_says_that_sent_data_stays_sent() {
        let mut a = Producer {
            sending: true,
            ..Default::default()
        };
        a.cancel();
        assert!(a.error.is_none());
        assert!(a.note.unwrap().contains("cannot be recalled"));
    }
    #[test]
    fn busy_composer_keeps_one_stop_target_and_queues_only_on_request() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut f = eframe::Frame::_new_kittest();
        s.producer.example_busy();
        s.producer.chain = Some(threads::Chain::default());
        let mut tick = |s: &mut Studio, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                    events,
                    ..Default::default()
                },
                |ctx| s.update(ctx, &mut f),
            )
        };
        let hit = |p, pressed| {
            vec![
                Event::PointerMoved(p),
                Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let find_text = |out: &FullOutput, caption: &str| {
            out.shapes.iter().find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == caption => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
        };
        for _ in 0..3 {
            let _ = tick(&mut s, vec![]);
        }
        let out = tick(&mut s, vec![]);
        for text in [
            "Skills",
            "Team",
            "Up next",
            "Tell it now",
            "Edit & retry",
            "Branch",
        ] {
            assert!(
                find_text(&out, text).is_none(),
                "Unexpected busy action {text}"
            );
        }
        let stop_at = |out: &FullOutput| -> Vec<_> {
            out.shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Circle(c) if c.radius == 14.5 && c.fill == FG => Some(c.center),
                    _ => None,
                })
                .collect()
        };
        let stops = stop_at(&out);
        assert_eq!(stops.len(), 1);
        let stop = stops[0];
        assert!(stop.x > 900. && stop.x < 987. && stop.y > 520. && stop.y < 663.);
        s.producer.prompt = "Move that fill back".into();
        let draft = tick(&mut s, vec![]);
        let queue = find_text(&draft, "Up next").expect("Queue appears when typing");
        assert!(queue.x + 38. < stop.x && (queue.y - stop.y).abs() < 6.);
        for pressed in [true, false] {
            let _ = tick(&mut s, hit(queue, pressed));
        }
        assert_eq!(s.producer.followups[0].0, "Move that fill back");
        assert!(s.producer.prompt.is_empty() && s.producer.sending);
        // The waiting message has a row of its own, so Stop may have moved.
        let out = tick(&mut s, vec![]);
        let stop = stop_at(&out)[0];
        for pressed in [true, false] {
            let _ = tick(&mut s, hit(stop, pressed));
        }
        assert!(!s.producer.busy());
        // Stopping keeps what waits, but does not send it.
        assert_eq!(s.producer.followups.len(), 1);
        assert!(s.producer.prompt.contains("drums"));
    }
    #[test]
    fn skills_are_reachable_at_minimum_size() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut f = eframe::Frame::_new_kittest();
        s.producer.provider = Provider::Google;
        s.producer.connection = Some(Connected {
            identity: "Google · Antigravity CLI".into(),
            model: "gemini-test".into(),
            audio: true,
            ..Default::default()
        });
        s.producer.prompt = "Write a lo-fi bassline".into();
        let mut tick = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                    events,
                    ..Default::default()
                },
                |ctx| s.update(ctx, &mut f),
            )
        };
        let find = |out: &FullOutput, caption: &str| {
            out.shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == caption => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {caption}"))
        };
        for _ in 0..3 {
            let _ = tick(vec![]);
        }
        let before = tick(vec![]);
        // The paperclip is the nearest icon before the model picker.
        let model = find(&before, "Gemini Test");
        assert!(model.y < 640., "Send is off screen");
        let pos = before
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Mesh(mesh)
                    if mesh.vertices.len() == 4 && mesh.texture_id != TextureId::default() =>
                {
                    Some(mesh.calc_bounds().center())
                }
                _ => None,
            })
            .filter(|p| p.x < model.x && (p.y - model.y).abs() < 4.)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("paperclip");
        for pressed in [true, false] {
            let _ = tick(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        for _ in 0..3 {
            let _ = tick(vec![]);
        }
        let pin = find(&tick(vec![]), "Pinned skills & clip lock");
        for _ in 0..4 {
            let _ = tick(vec![Event::PointerMoved(pin)]);
        }
        let item = find(&tick(vec![]), "Edit selected clip only");
        assert!(item.x > 0. && item.x < 1000. && item.y > 0. && item.y < 680.);
    }
}
