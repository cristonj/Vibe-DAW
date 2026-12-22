//! Coordinates Producer requests, thread state, and review of proposed project edits.

use crate::{model::Project, skin::*};
use crate::{
    producer::{
        Proposal, Request, Skills,
        skills::{Guide, STYLES, TASKS},
    },
    providers::{Connected, Job, Output, Provider},
    studio::*,
};
use eframe::egui::*;
use std::time::Duration;

mod activity;
mod chart;
mod compose;
mod controls;
mod conversations;
mod ideas;
mod markdown;
mod picker;
pub(crate) mod remote;
mod settings;
#[cfg(test)]
mod thread_tests;
mod threads;
mod work;
use conversations::{Conversation, Library, Turn};
use serde::{Deserialize, Serialize};
pub(crate) use settings::StudioPrefs;
use settings::{Preferences, Settings, slot};
use std::time::Instant;
use threads::Permission;
pub(crate) use threads::{Archive, ThreadEdit};

const MAX_PROMPT_CHARS: usize = 4_000;
const MAX_DRAFTS: usize = 8;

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
struct ApprovedHistory {
    provider: Provider,
    sent: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Producer {
    preview_take: Option<usize>,
    producer_notes: String,
    commands: Vec<crate::producer::actions::Action>,
    pub(crate) audition_end: Option<f32>,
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
    pending: Option<Proposal>,
    /// The draft of the message in progress, once it differs from the song.
    draft: Option<Project>,
    mode: Mode,
    audio: bool,
    audio_beat: f32,
    logout: bool,
    error: Option<String>,
    sent: String,
    started: Option<Instant>,
    prefs: Preferences,
    settings: Option<Settings>,
    review: Option<Request>,
    // Only the recent messages actually sent to this provider in this session.
    approved_history: Option<ApprovedHistory>,
    history_start: usize,
    // Only the selected thread owns the flat list of its siblings.
    chats: Vec<Producer>,
    permission: Permission,
    passes: u8,
    remaining: u8,
    starred: bool,
    archived: bool,
    updated: u64,
    unread: bool,
    /// The song moved on since the current request started.
    outdated: bool,
    repo: Option<crate::versions::Repo>,
    reset_accounts: bool,
    followups: Vec<(String, crate::producer::MessageFocus)>,
    chain: Option<threads::Chain>,
    ready: bool,
    restored_model: Option<(String, Option<String>)>,
    chat_name: String,
    library: Library,
    current_origin: String,
    history_thread: Option<u64>,
    chat_id: u64,
    shared: bool,
    failed_prompt: Option<String>,
    demo_reply: bool,
    confirm_logout: bool,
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
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.prompt.clear();
        self.permission = Permission::AutoEdit;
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
    pub(crate) fn example_auto(&mut self) {
        self.example();
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.chat_name = "Open up the chorus".into();
        self.permission = Permission::AutoEdit;
        self.passes = 3;
    }
    pub(crate) fn example_title(&mut self, title: &str) {
        self.chat_name = title.into();
    }
    pub(crate) fn example_draft(&mut self, project: &Project) {
        self.example_busy();
        let mut song = project.clone();
        if let Some(c) = song.tracks.first_mut().and_then(|t| t.clips.first_mut()) {
            c.name = "A long revised phrase in the first verse".into();
        }
        self.draft = Some(song);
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
    pub fn preview(&self) -> Option<&Project> {
        let drafting = self.draft.as_ref().filter(|_| !self.outdated);
        let Some(p) = &self.pending else {
            return drafting;
        };
        if let Some(crate::producer::actions::Action::Alternative { song, .. }) =
            self.preview_take.and_then(|i| p.actions.get(i))
        {
            return Some(song);
        }
        Some(&p.project)
    }
    pub fn first_change(&self, before: &Project) -> Option<f32> {
        let preview = self.preview()?;
        let end = preview.beats();
        preview
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(i, t)| {
                let clips = t.clips.iter().enumerate().filter_map(move |(j, c)| {
                    if before.tracks.get(i).and_then(|t| t.clips.get(j)) != Some(c) {
                        Some(c.start)
                    } else {
                        None
                    }
                });
                let curves = t.automation.active().filter_map(move |lane| {
                    let old = before
                        .tracks
                        .get(i)
                        .and_then(|t| t.automation.lane(lane.target));
                    if old == Some(lane) {
                        return None;
                    }
                    // The ramp into a changed point starts at its previous anchor.
                    let common = old.map_or(0, |v| {
                        v.points
                            .iter()
                            .zip(&lane.points)
                            .take_while(|(a, b)| a == b)
                            .count()
                    });
                    let beat = lane.points[common.saturating_sub(1)].beat;
                    (beat < end).then_some(beat)
                });
                clips.chain(curves)
            })
            .min_by(f32::total_cmp)
    }
    fn busy(&self) -> bool {
        self.job.is_some() || self.sending
    }
    fn pinned(&self) -> bool {
        self.busy() || self.pending.is_some() || self.review.is_some()
    }
    pub fn clear(&mut self) {
        self.reset_accounts = true;
        self.revoke_session();
    }
    pub(crate) fn clear_project(&mut self) {
        self.job = None;
        self.sending = false;
        self.sent.clear();
        self.logout = false;
        self.repo = None;
        self.chats.clear();
        self.reset_thread();
    }
    fn reset_thread(&mut self) {
        self.approved_history = None;
        self.history_start = 0;
        self.inputs = Default::default();
        self.chat_id = threads::next_id();
        self.history_thread = None;
        self.ideas = None;
        self.followups.clear();
        self.permission = Permission::default();
        self.passes = 1;
        self.remaining = 0;
        self.starred = false;
        self.archived = false;
        self.updated = threads::now();
        self.unread = false;
        self.outdated = false;
        self.chain = None;
        self.ready = false;
        self.demo_reply = false;
        self.review = None;
        self.history.clear();
        self.producer_notes.clear();
        self.commands.clear();
        self.pending = None;
        self.prompt.clear();
        self.chat_name.clear();
        self.queue.clear();
        self.skills.clip_only = false;
        self.error = None;
        self.audio = false;
        self.failed_prompt = None;
        self.confirm_logout = false;
        self.library.reset();
    }
    pub fn invalidate(&mut self) -> bool {
        let mut changed = self.expire();
        for a in &mut self.chats {
            changed |= a.expire();
        }
        changed
    }
    fn expire(&mut self) -> bool {
        self.ideas = None;
        if self.review.take().is_some() {
            self.error = Some("Project changed. Check the request again before sharing.".into());
            return true;
        }
        if (self.sending || self.pending.is_some() || self.ready) && !self.outdated {
            // Its result still lands, combined with what changed.
            self.outdated = true;
            return self.pending.is_some();
        }
        false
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
                notes: self.producer_notes.clone(),
                repo: self.repo.clone(),
                ..Default::default()
            },
        ));
    }
    fn submit(&mut self, mut request: Request) {
        if self.permission == Permission::ReadOnly && (!request.ask || self.mode == Mode::Edit) {
            self.error = Some("Read only · Choose Ask or Plan.".into());
            return;
        }
        self.review = None;
        self.error = None;
        self.failed_prompt = None;
        if self.connection.is_none() {
            self.error = Some("Reconnect before sending.".into());
            return;
        }
        self.outdated = false;
        self.ready = false;
        if request.history.is_empty() {
            // Continue from here after "Send without chat history".
            self.history_start = self.history.len();
            self.approved_history = None;
        } else if self.needs_review() {
            self.approved_history = Some(ApprovedHistory {
                provider: self.provider,
                sent: request.history.clone(),
            });
        }
        self.chain = self.chain_for(&request);
        self.remaining = if self.chain.is_some()
            && self.mode == Mode::Edit
            && self.permission == Permission::AutoEdit
        {
            self.passes.clamp(1, 3) - 1
        } else {
            0
        };
        let started = Instant::now();
        // "Send without chat history" starts a conversation of its own.
        request.conversation = self
            .conversation()
            .filter(|(_, turns)| *turns == 0 || !request.history.is_empty());
        if !request.attachments.is_empty() {
            self.inputs.sent = std::mem::take(&mut self.inputs.files);
        }
        self.lead(request);
        self.shared = false;
        self.sent = std::mem::take(&mut self.prompt);
        self.current_origin = self.route();
        self.audio = false;
        self.sending = true;
        self.started = Some(started);
    }
    fn request(&mut self, mut request: Request) {
        if self.pinned() || self.connection.is_none() || request.prompt.trim().is_empty() {
            return;
        }
        if self.permission == Permission::ReadOnly && (self.mode == Mode::Edit || !request.ask) {
            self.error = Some("Read only · Choose Ask or Plan.".into());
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
        if self.needs_review() || !request.attachments.is_empty() {
            self.review = Some(request)
        } else {
            self.submit(request)
        }
    }
    fn recent_history(&self) -> &[Turn] {
        let n = self.history.len();
        &self.history[self.history_start.min(n).max(n.saturating_sub(3))..]
    }
    fn needs_review(&self) -> bool {
        self.recent_history().iter().any(|t| {
            (t.provider != self.provider || t.shared)
                && !self.approved_history.as_ref().is_some_and(|review| {
                    review.provider == self.provider
                        && review
                            .sent
                            .iter()
                            .any(|(q, a)| q == &t.question && a == &t.answer)
                })
        })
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
    fn checkpoint_turn(
        &mut self,
        old: &Project,
        proposal: &crate::producer::Proposal,
        history: &mut crate::model::History,
    ) {
        let turn = crate::model::ObjectId::new().0;
        let title = conversations::caption(&self.chat_name, &self.history, &self.prompt)
            .chars()
            .take(100)
            .collect();
        let author = crate::versions::Author::Producer {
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
        };
        history.finish();
        history.versions.proposal = Some((author, proposal.message.clone()));
        if let Some(last) = self.history.last_mut() {
            last.work.applied(old, &proposal.project, turn)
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
            for (s, _) in job.steering_updates() {
                prompt.push_str("\n\n");
                prompt.push_str(&s);
            }
        }
        prompt
    }
    fn fail(&mut self, msg: String) {
        if self.sending {
            self.sent = self.recovery_prompt();
            self.inputs.files = std::mem::take(&mut self.inputs.sent);
            if self.prompt.is_empty() {
                self.prompt = std::mem::take(&mut self.sent)
            } else {
                self.failed_prompt = Some(std::mem::take(&mut self.sent))
            }
        }
        self.chain = None;
        self.remaining = 0;
        self.ready = false;
        self.error = Some(msg);
        self.sending = false;
        self.job = None;
        self.draft = None;
        self.ready_client();
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        ctx.request_repaint_after(Duration::from_millis(70));
        if let Some(draft) = job.draft() {
            self.draft = Some(draft);
        }
        match job.result.try_recv() {
            Ok(Ok(Output::Connected(mut c))) => {
                if !self.prefs.select(self.provider, &mut c) {
                    self.error = Some("A saved model or reasoning level is unavailable. Review the current selection before sending.".into());
                }
                self.prefs.disconnected[slot(self.provider)] = false;
                self.connection = Some(c);
                self.select_restored_model();
                self.ready_client();
            }
            Ok(Ok(Output::SignedOut)) => {
                self.connection = None;
                if self.logout {
                    self.disconnect();
                }
            }
            Ok(Ok(Output::Reply(mut reply))) => {
                if !self.inputs.sent.is_empty() {
                    self.sent.push_str("\n\n📎 ");
                    self.sent.push_str(
                        &self
                            .inputs
                            .sent
                            .iter()
                            .map(|f| f.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                    self.inputs.sent.clear();
                }
                let mut boundaries = vec![];
                for (text, status) in job.steering_updates() {
                    if status == "Steered" {
                        boundaries.push(self.sent.len());
                        self.sent.push_str("\n\n");
                        self.sent.push_str(&text);
                    }
                }
                let generated = conversations::extract_title(&mut reply.message);
                if self.history.is_empty() && self.chat_name.trim().is_empty() {
                    self.chat_name =
                        generated.unwrap_or_else(|| conversations::short_title(&self.sent));
                }
                for (text, selection) in job.unsent() {
                    // Too late for this reply, so it becomes the next message.
                    if self.chain.is_some() {
                        self.followups.push((text, selection))
                    } else {
                        self.queue.push(text)
                    }
                }
                self.history.push(Turn {
                    work: conversations::Work {
                        boundaries,
                        rows: job.rows(true),
                        checks: reply.checks.clone(),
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
                    shared: self.shared,
                });
                if let Some(notes) = reply.notes.clone() {
                    self.producer_notes = notes;
                }
                if (!reply.changes.is_empty() || !reply.actions.is_empty())
                    && self.permission != Permission::ReadOnly
                    && self.mode == Mode::Edit
                {
                    self.preview_take = None;
                    self.pending = Some(reply);
                } else {
                    self.commands
                        .extend(reply.actions.into_iter().filter(|a| a.read_only()));
                }
                self.ready = true;
                self.advance_queue();
            }
            Ok(Err(e)) => self.fail(if self.logout {
                format!("Sign-out unconfirmed. Reconnect to check. {e:#}")
            } else {
                format!("{e:#}")
            }),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.fail("Provider disconnected.".into())
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
        }
        self.job = None;
        self.draft = None;
        self.logout = false;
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
            self.approved_history = None;
            self.accounts[slot(self.provider)] = self.connection.take();
            self.connection = self.accounts[slot(p)].take();
            self.provider = p;
        }
    }
    fn change_provider(&mut self, p: Provider) {
        if p != self.provider && !self.pinned() {
            self.switch_route(p);
            self.error = None;
            self.audio = false;
            self.confirm_logout = false;
            self.resume();
            self.remember();
        }
    }
    fn cancel(&mut self) {
        let msg = if self.logout {
            "Sign-out unconfirmed. Reconnect to check."
        } else if self.sending {
            "Cancelled. Sent data cannot be recalled."
        } else {
            "Sign-in cancelled."
        };
        self.fail(msg.into());
        self.logout = false;
    }
    fn disconnect(&mut self) {
        self.stop_check();
        self.clear();
        crate::providers::close();
        self.connection = None;
        self.prefs.disconnected[slot(self.provider)] = true;
        self.remember();
    }
    fn connect(&mut self) {
        self.stop_check();
        self.error = None;
        self.logout = false;
        self.connection = None;
        self.audio = false;
        self.sending = false;
        self.job = Some(Job::start(self.provider, None, None))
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
        Stroke::new(1.4_f32, DIM),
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
    if !a.followups.is_empty() && !a.can_chain() {
        ui.label(title("Paused follow-ups", 13.));
        let mut restore = None;
        let mut delete = None;
        for (i, (s, _)) in a.followups.iter().enumerate() {
            ui.horizontal(|ui| {
                if tool(ui, Icon::Trash, "Remove follow-up").clicked() {
                    delete = Some(i);
                }
                if ui
                    .add_enabled(
                        !a.pinned() && a.prompt.is_empty(),
                        InkButton::new(s).truncate(),
                    )
                    .on_hover_text("Move to the empty composer")
                    .clicked()
                {
                    restore = Some(i);
                }
            });
        }
        if let Some(i) = restore {
            a.prompt = a.followups.remove(i).0;
            *focus = true;
        } else if let Some(i) = delete {
            a.followups.remove(i);
        }
    }
    if !a.queue.is_empty() {
        let mut use_draft = None;
        let mut delete = None;
        ui.label(title("Queued drafts", 13.));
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
    if let Some(err) = &a.error {
        ui.colored_label(AMBER, err);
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
        if a.connection.is_none() {
            ui.hyperlink_to("Official CLI setup", a.provider.install());
        }
    }
}

#[derive(Default)]
struct ProposalActions {
    preview: bool,
    take: Option<usize>,
    fork: bool,
    apply: bool,
    discard: bool,
}

fn proposal_controls(ui: &mut Ui, a: &Producer, auditioning: bool) -> ProposalActions {
    let mut actions = ProposalActions::default();
    if let Some(p) = &a.pending {
        ui.add_space(5.);
        frame(BASE, 10, 10).corner_radius(6.).stroke(Stroke::new(1.0_f32, ACCENT)).show(ui, |ui| {
            ui.label(title("Changes to review", 15.));
            if a.outdated {
                label(ui, "The song changed during this request. Keep combines both. Fork opens this result on its own.");
            }
            for (i,action) in p.actions.iter().enumerate() {
                if let crate::producer::actions::Action::Alternative{name,..}=action {
                    let playing=auditioning && a.preview_take==Some(i);
                    let verb=if playing {"Stop"}else{"Listen"};
                    if ui.add(InkButton::selectable(playing,format!("{verb} · {name}"))).on_hover_text("Keep saves this version alongside your original").clicked(){
                        actions.take=Some(i);
                        actions.preview=true;
                    }
                }else{label(ui,&format!("After Keep · {}",action.description()));}
            }
            for change in p.changes.iter().chain(&p.checks) {
                ui.label(RichText::new(change).size(13.));
            }
            ui.separator();
            if !p.changes.is_empty(){
                let playing=auditioning && a.preview_take.is_none();
                actions.preview |= control(
                    ui,
                    if playing { Icon::Stop } else { Icon::Play },
                    if playing { "Stop preview" } else { "Audition changes" },
                    "Preview without editing the song",
                    RAISED,
                    VIOLET.lerp_to_gamma(FG,0.28),
                ).clicked();
            }
            ui.horizontal(|ui| {
                actions.apply = keep_control(ui).clicked();
                if a.outdated {
                    actions.fork = ui.ink_button("Fork").clicked();
                }
                actions.discard = ui.ink_button("Discard").clicked();
            });
        });
    }

    actions
}

fn composer_height(a: &Producer) -> f32 {
    const RUNNING: f32 = 147.;
    const FOLLOWUPS: f32 = 37.;
    const IDLE: f32 = 179.;
    const ATTACHMENTS: f32 = 34.;
    if a.review.is_some() || a.pending.is_some() {
        9.
    } else if a.busy() {
        if a.can_chain() && !a.followups.is_empty() {
            RUNNING + FOLLOWUPS
        } else {
            RUNNING
        }
    } else {
        IDLE + a.inputs.height()
            + if a.audio || a.active_skills().clip_only {
                ATTACHMENTS
            } else {
                0.
            }
    }
}

impl Studio {
    pub fn producer_ui(&mut self, ui: &mut Ui) {
        if self.thread_browser(ui) {
            return;
        }
        let capture_skills = self.capture_target("skills");
        let menu = self.producer_settings.take();
        let capture_model = self.capture_target("models");
        let capture_insert = self.capture_target("insert");
        let capture_setup = self.capture_target("setup")
            || matches!(menu, Some(crate::studio::ProducerSettings::Account));

        let capture_threads = self.capture_target("chats");
        let capture_permission = self.capture_target("permissions");
        let mut revert = None;
        let mut browse = false;
        let mut toggle_column = false;
        let mut show_history = false;
        let mut proposal = ProposalActions::default();
        let mut new_thread = false;
        let other_busy = (0..self.project_count())
            .any(|i| self.project_at(i).1.all().any(|a| a.sending || a.logout));
        let a = &mut self.producer;

        let w = ui.available_width();
        ui.horizontal(|ui| {
            controls::account_header(ui, a, &mut self.status, capture_setup, other_busy);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Hide Producer").clicked() {
                    self.show_producer = false;
                }
                new_thread = tool(ui, Icon::NewChat, shortcut!("New thread · ", "T")).clicked();
                let threads = ui.add(
                    InkButton::new(title("Threads", 13.).color(DIM)).frame_when_inactive(false),
                );
                if let Some(col) = a.indicator() {
                    ui.painter()
                        .circle_filled(threads.rect.right_top() + vec2(-2., 5.), 3., col);
                }
                browse = threads
                    .on_hover_text(shortcut!("Browse all threads · ", "P"))
                    .clicked();
            });
        });
        // Lay out the pencil first. Even a tiny overrun here feeds into the
        // resizable side panel's saved width on every repaint.
        ui.allocate_ui_with_layout(vec2(w, 30.), Layout::right_to_left(Align::Center), |ui| {
            let chats = tool(ui, Icon::More, "Rename, pin or manage threads");
            show_history = tool(ui, Icon::History, shortcut!("Project history · ", "H")).clicked();
            toggle_column = tool(
                ui,
                Icon::ThreadColumn,
                shortcut!("Toggle thread column · ", "B"),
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
                .on_hover_text(shortcut!("Browse all threads · ", "P"))
                .clicked();
            Popup::menu(&chats)
                .gap(4.)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| a.thread_picker(ui));
            if capture_threads {
                Popup::open_id(ui.ctx(), Popup::default_response_id(&chats));
            }
        });
        ui.separator();
        let reserve = composer_height(a);
        let stick = ui.id().with(("latest message", a.chat_id));
        let h = (ui.available_height() - reserve).max(42.);
        let chat = ScrollArea::vertical()
            .id_salt(("producer_chat", a.chat_id))
            .auto_shrink([false, false])
            .max_height(h)
            .stick_to_bottom(!a.history.is_empty() || a.pinned() || a.error.is_some())
            .show(ui, |ui| {
                ui.set_width(w - 10.);
                if a.history.is_empty() && a.error.is_none() && !a.pinned() {
                    ui.add_space((h * 0.06).clamp(1., 32.));
                    self.focus_prompt |=
                        a.session_ideas(ui, &self.project, self.track, self.clip, self.note);
                }

                if a.transcript(ui, &self.history, &mut revert) {
                    self.focus_prompt = true;
                }
                if a.sending {
                    conversations::user_message(ui, &a.sent);
                    if let Some(job) = &a.job {
                        for (text, state) in job.steering_updates() {
                            conversations::steer_message(ui, &text, state);
                        }
                    }
                }
                if a.busy() {
                    activity::show(ui, a);
                }
                queued_prompts(ui, a, &mut self.focus_prompt);
                proposal = proposal_controls(ui, a, self.auditioning);
                request_error(ui, a);
                controls::confirm(ui, a);
                if ui
                    .data_mut(|d| d.remove_temp::<bool>(stick))
                    .unwrap_or(false)
                {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });
        if chat.content_size.y - chat.inner_rect.height() - chat.state.offset.y > 80. {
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
        if a.pending.is_none() && a.review.is_none() {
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
                    capture_skills,
                    capture_model,
                    capture_insert,
                    capture_permission,
                },
                &mut self.focus_prompt,
                &mut new_thread,
            );
        }
        a.remember();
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
        let ProposalActions {
            preview,
            take,
            fork,
            apply,
            discard,
        } = proposal;
        if fork {
            self.queue(Action::ForkResult);
        }
        if let Some(id) = revert {
            self.queue(Action::Revert(id));
        }
        if preview {
            let start = !self.auditioning || take != self.producer.preview_take;
            self.producer.preview_take = take;
            self.preview_changes(start)
        }
        if (apply && self.producer.permission != Permission::ReadOnly) || discard {
            self.decide_proposal(apply);
        }
    }
    fn decide_proposal(&mut self, apply: bool) {
        if self.auditioning {
            self.preview_changes(false)
        }
        if self.producer.pending.is_some()
            && let Some(turn) = self.producer.history.last_mut()
        {
            turn.answer.push_str(if apply {
                "\n\nChanges kept"
            } else {
                "\n\nProposal discarded"
            });
        }
        let moved = std::mem::take(&mut self.producer.outdated);
        if let Some(mut p) = self.producer.pending.take()
            && apply
        {
            if moved {
                p.rebase(&self.project)
            }
            // Producer edits music. A cloud copy may have acquired its
            // new title while this request was running or under review.
            if p.changes.is_empty() {
                self.producer.commands.extend(p.actions);
                return;
            }
            crate::producer::actions::branch_first(
                &mut p.actions,
                &mut self.history.versions,
                &self.project,
            );
            self.producer
                .checkpoint_turn(&self.project, &p, &mut self.history);
            self.producer.commands.extend(p.actions);
            let focus = self.focused();
            let mut song = p.project;
            if song.name == p.base.name {
                song.name.clone_from(&self.project.name);
            }
            self.project = song;
            self.refocus(focus);
            self.status = shortcut!("Changes kept · ", "Z", " to undo all").into();
            self.roll_focus = true;
            self.note = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Project, studio::Action};
    use eframe::App;
    #[test]
    fn mixed_history_requires_consent_and_an_edit_revokes_it() {
        let mut a = Producer::default();
        a.example();
        a.accounts[slot(Provider::OpenAI)] = Some(Connected {
            model: "other".into(),
            ..Default::default()
        });
        a.audio = true;
        a.change_provider(Provider::OpenAI);
        assert_eq!(a.history.len(), 1);
        assert_eq!(a.connection.as_ref().unwrap().model, "other");
        assert!(!a.audio);
        a.change_provider(Provider::Google);
        a.mode = Mode::Plan;
        a.request(Request {
            attachments: vec![],
            focus: Default::default(),
            project: Project::default(),
            track: 0,
            clip: None,
            note: None,
            beat: 0.,
            ask: true,
            audio: false,
            history: vec![],
            conversation: None,
            prompt: a.prompt.clone(),
            skills: Skills::default(),
        });
        let check = a.review.as_ref().unwrap();
        assert_eq!(check.history.len(), 1);
        assert!(check.prompt.contains("production plan"));
        assert!(a.job.is_none() && !a.sending);
        a.change_provider(Provider::OpenAI);
        assert_eq!(a.provider, Provider::Google);
        assert!(a.invalidate() && a.review.is_none());
        assert!(!a.prompt.is_empty());
    }
    #[test]
    fn sharing_review_covers_only_approved_history_for_this_session() {
        let mut a = Producer::default();
        a.example();
        a.history[0].shared = true;
        assert!(a.needs_review());
        let (tx, rx) = std::sync::mpsc::channel();
        a.fixture = Some(tx);
        a.connection = Some(Connected {
            model: "test".into(),
            ..Default::default()
        });
        let send = |a: &mut Producer| {
            a.request(Request {
                attachments: vec![],
                focus: Default::default(),
                project: Project::default(),
                track: 0,
                clip: None,
                note: None,
                beat: 0.,
                ask: true,
                audio: false,
                history: vec![],
                conversation: None,
                prompt: "Next".into(),
                skills: Skills::default(),
            })
        };
        send(&mut a);
        let req = a.review.take().unwrap();
        a.submit(req);
        assert_eq!(rx.try_recv().unwrap().0.history.len(), 1);
        assert!(!a.needs_review());
        a.history[0].answer.push('!');
        assert!(a.needs_review());
        a.history[0].answer.pop();
        a.revoke_session();
        assert!(a.needs_review());
        a.sending = false;
        send(&mut a);
        let mut req = a.review.take().unwrap();
        req.history.clear();
        a.submit(req);
        let req = rx.try_recv().unwrap().0;
        assert!(req.history.is_empty() && req.conversation.is_none());
        assert!(a.recent_history().is_empty() && !a.needs_review());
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
    fn cancellation_distinguishes_login_from_sending() {
        let mut a = Producer::default();
        a.cancel();
        assert_eq!(a.error.as_deref(), Some("Sign-in cancelled."));
        a.sending = true;
        a.cancel();
        assert!(a.error.unwrap().contains("cannot be recalled"));
    }
    #[test]
    fn busy_composer_keeps_one_stop_target_and_queues_only_on_request() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut f = eframe::Frame::_new_kittest();
        s.producer.example_busy();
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
            "Queue draft",
            "Setup",
            "Account",
            "Edit & retry",
            "Branch",
        ] {
            assert!(
                find_text(&out, text).is_none(),
                "Unexpected busy action {text}"
            );
        }
        let stops: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Circle(c) if c.radius == 14.5 && c.fill == FG => Some(c.center),
                _ => None,
            })
            .collect();
        assert_eq!(stops.len(), 1);
        let stop = stops[0];
        assert!(stop.x > 900. && stop.x < 987. && stop.y > 520. && stop.y < 663.);
        s.producer.prompt = "Move that fill back".into();
        let draft = tick(&mut s, vec![]);
        let queue = find_text(&draft, "Queue draft").expect("Queue appears when typing");
        assert!(queue.x + 38. < stop.x && (queue.y - stop.y).abs() < 6.);
        for pressed in [true, false] {
            let _ = tick(&mut s, hit(queue, pressed));
        }
        assert_eq!(s.producer.queue, ["Move that fill back"]);
        assert!(s.producer.prompt.is_empty() && s.producer.sending);
        for pressed in [true, false] {
            let _ = tick(&mut s, hit(stop, pressed));
        }
        assert!(!s.producer.busy());
        assert_eq!(s.producer.queue.len(), 1);
        assert!(s.producer.prompt.contains("drums"));
    }
    #[test]
    fn google_switch_and_skills_are_reachable_at_minimum_size() {
        for (menu, expected) in [
            ("Setup", "Switch Google accounts"),
            ("Account", "Disconnect Google"),
            ("Skills", "Edit selected clip only"),
        ] {
            let ctx = Context::default();
            let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
            let mut f = eframe::Frame::_new_kittest();
            s.producer.provider = Provider::Google;
            if menu != "Setup" {
                s.producer.connection = Some(Connected {
                    identity: "Google · Antigravity CLI".into(),
                    model: "gemini-test".into(),
                    audio: true,
                    models: vec![],
                    ..Default::default()
                });
                s.producer.audio = true;
                s.producer.prompt = "Write a lo-fi bassline".into();
                if menu == "Account" {
                    s.producer.set_permission(Permission::AutoEdit);
                    s.producer.passes = 3;
                    s.producer.history.push(Turn {
                        work: Default::default(),
                        mode: Mode::Ask,
                        provider: Provider::Google,
                        origin: "old account".into(),
                        worked_secs: None,
                        question: "A".into(),
                        answer: "B".into(),
                        shared: false,
                    });
                }
            }
            let size = vec2(1000., 680.);
            let mut tick = |events, account: bool| {
                if account {
                    s.producer_settings = Some(crate::studio::ProducerSettings::Account);
                }
                ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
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
                    .unwrap_or_else(|| panic!("Missing {caption} in {menu}"))
            };
            for _ in 0..3 {
                let _ = tick(vec![], false);
            }
            let before = tick(vec![], false);

            if menu != "Setup" {
                let send = find(&before, "Gemini Test");
                assert!(send.y < 640., "Send is off screen");
            }
            if menu == "Skills" {
                // The paperclip is the nearest icon before the model picker.
                let model = find(&before, "Gemini Test");
                let pos = before
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        Shape::Mesh(mesh)
                            if mesh.vertices.len() == 4
                                && mesh.texture_id != TextureId::default() =>
                        {
                            Some(mesh.calc_bounds().center())
                        }
                        _ => None,
                    })
                    .filter(|p| p.x < model.x && (p.y - model.y).abs() < 4.)
                    .max_by(|a, b| a.x.total_cmp(&b.x))
                    .expect("paperclip");
                for pressed in [true, false] {
                    let _ = tick(
                        vec![
                            Event::PointerMoved(pos),
                            Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: Modifiers::NONE,
                            },
                        ],
                        false,
                    );
                }
            } else {
                let _ = tick(vec![], true);
            }
            for _ in 0..3 {
                let _ = tick(vec![], false);
            }
            if menu == "Skills" {
                let pin = find(&tick(vec![], false), "Pinned skills & clip lock");
                for _ in 0..4 {
                    let _ = tick(vec![Event::PointerMoved(pin)], false);
                }
            }
            let popup = tick(vec![], false);
            let item = find(&popup, expected);
            assert!(item.x > 0. && item.x < 1000. && item.y > 0. && item.y < 680.);
            if menu != "Skills" && crate::providers::google_logout_command().is_some() {
                let copy = find(&popup, "Copy sign-out command");
                assert!(copy.y < 680.);
                if menu == "Account" {
                    for pressed in [true, false] {
                        let _ = tick(
                            vec![
                                Event::PointerMoved(copy),
                                Event::PointerButton {
                                    pos: copy,
                                    button: PointerButton::Primary,
                                    pressed,
                                    modifiers: Modifiers::NONE,
                                },
                            ],
                            false,
                        );
                    }
                    assert!(s.producer.connection.is_none());
                    // The local thread and its permission survive sign-out. Sharing needs a new review.
                    assert_eq!(s.producer.prompt, "Write a lo-fi bassline");
                    assert!(s.producer.prefs.disconnected[slot(Provider::Google)]);
                    assert!(!s.producer.audio && s.producer.permission == Permission::AutoEdit);
                    assert_eq!(s.producer.passes, 1);
                    assert!(s.producer.history[0].shared && s.producer.needs_review());
                }
            }
        }
    }
    #[test]
    fn audition_starts_at_the_proposed_automation_ramp() {
        let source = Project::demo();
        let pending = Some(
            Proposal::parse(
                r#"{"message":"Fade","edits":[{"op":"automation","track":0,"target":"volume","points":[[12,-6],[16,-24]]}]}"#,
                &source,
                false,
            )
            .unwrap(),
        );
        let producer = Producer {
            pending,
            ..Default::default()
        };
        assert_eq!(producer.first_change(&source), Some(12.));
    }
    #[test]
    fn review_discard_keep_and_undo() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut f = eframe::Frame::_new_kittest();
        // Leave the two bars after the rewritten clip free for the duplication.
        s.project.tracks[0].clips.truncate(2);
        s.select(0, Some(1));
        let requested = s.project.clone();
        // The copy was confirmed after the request snapshot was taken.
        s.project.name.push_str(" (copy)");
        let baseline = s.project.clone();
        let preview = |p: &Project| {
            Proposal::parse(
                r#"{"message":"New voicing","edits":[{"op":"notes","track":0,"clip":1,"notes":[{"pitch":54,"start":0,"duration":1,"velocity":0.8}]}]}"#,
                p,
                false,
            )
            .unwrap()
        };
        s.producer.connection = Some(Connected {
            model: "test".into(),
            models: vec![],
            audio: true,
            identity: "artist@example.org".into(),
            ..Default::default()
        });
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
        for caption in ["Discard", "Keep"] {
            s.producer.pending = Some(preview(&requested));
            assert_eq!(s.producer.first_change(&baseline), Some(8.));
            for _ in 0..3 {
                let _ = tick(&mut s, vec![]);
            }
            let ui = tick(&mut s, vec![]);
            let pos = ui
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == caption => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect("Review action visible");
            for pressed in [true, false] {
                let _ = tick(
                    &mut s,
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
            assert!(s.producer.pending.is_none());
            assert_eq!(s.project.name, baseline.name);
            if caption == "Keep" {
                assert_ne!(s.project, baseline);
                assert_eq!(s.clip, Some(1));
                s.duplicate();
                assert_eq!(s.clip, Some(2));
                assert_eq!(s.selected().unwrap().notes[0].pitch, 54);
                s.queue(Action::Undo);
                let _ = tick(&mut s, vec![]);
            }
            assert_eq!(s.project, baseline);
        }
    }
}
