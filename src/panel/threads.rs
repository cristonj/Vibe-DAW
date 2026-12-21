//! Each live thread owns its transport, drafts and one proposal. Only the
//! foreground thread holds the preferences writer. Switching never drops a job.
use super::*;
use crate::model::{History, Selection};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Permission {
    ReadOnly,
    Review,
    /// Applies edits as they arrive. Every edit stays undoable.
    #[default]
    AutoEdit,
}
pub(crate) enum ThreadEdit {
    Rename(String),
    Pin,
    Archive,
    Delete,
}
pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(super) fn next_id() -> u64 {
    static ID: AtomicU64 = AtomicU64::new(1);
    ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
pub(super) struct Chain {
    focus: crate::producer::EditorFocus,
    track: usize,
    clip: Option<usize>,
    note: Option<usize>,
    beat: f32,
    skills: Skills,
}

impl Producer {
    pub(crate) fn fresh(&self) -> Self {
        Self {
            chat_id: next_id(),
            updated: now(),
            provider: self.provider,
            connection: self.connection.clone(),
            other: self.other.clone(),
            prefs: self.prefs.clone(),
            mode: self.mode,
            skills: Skills {
                clip_only: false,
                ..self.skills
            },
            permission: self.permission,
            ..Self::default()
        }
    }
    pub(crate) fn exchange(&mut self, next: &mut Self) {
        // Prefer the thread's own route. Pick up any account first connected in
        // another tab, without replacing a pinned request's model or effort.
        if !next.busy() {
            let (current, other) = if next.provider == self.provider {
                (&self.connection, &self.other)
            } else {
                (&self.other, &self.connection)
            };
            if next.connection.is_none() {
                next.connection = current.clone();
            }
            if next.other.is_none() {
                next.other = other.clone();
            }
            next.select_restored_model();
        }
        std::mem::swap(&mut self.settings, &mut next.settings);
        std::mem::swap(&mut self.prefs, &mut next.prefs);
        std::mem::swap(self, next);
        self.unread = false;
        self.confirm_logout = false;
        if !self.busy() && self.connection.is_none() && self.error.is_none() {
            self.resume();
        }
        self.remember();
    }
    pub(super) fn select_restored_model(&mut self) {
        if let Some(c) = &mut self.connection
            && let Some((model, effort)) = self.restored_model.take()
        {
            if !c.select_model(&model)
                || effort
                    .as_ref()
                    .is_some_and(|e| !c.available_efforts().contains(e))
            {
                self.error=Some("The saved model or effort is unavailable. Check this thread’s model before sending.".into());
            } else {
                c.effort = effort;
            }
        }
    }
    pub(super) fn push_thread(&mut self, mut next: Self) {
        debug_assert!(next.chats.is_empty());
        std::mem::swap(&mut self.chats, &mut next.chats);
        self.exchange(&mut next);
        if next.has_content() {
            self.chats.push(next);
        }
    }
    pub(crate) fn choose_thread(&mut self, id: u64) {
        if id == self.chat_id {
            return;
        }
        if let Some(i) = self.chats.iter().position(|a| a.chat_id == id) {
            let mut next = self.chats.remove(i);
            std::mem::swap(&mut self.chats, &mut next.chats);
            self.exchange(&mut next);
            if next.has_content() {
                self.chats.insert(i, next);
            }
        }
    }
    pub(crate) fn take_commands(&mut self) -> Vec<crate::producer::actions::Action> {
        let mut out = std::mem::take(&mut self.commands);
        for a in &mut self.chats {
            out.append(&mut a.commands)
        }
        out
    }
    pub(crate) fn all(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(self.chats.iter())
    }
    pub(crate) fn id(&self) -> u64 {
        self.chat_id
    }
    pub(crate) fn has_work(&self) -> bool {
        self.all()
            .any(|a| a.sending || a.pending.is_some() || a.review.is_some() || a.logout)
    }
    pub(crate) fn has_drafts(&self) -> bool {
        self.all().any(|a| {
            !a.prompt.is_empty()
                || !a.queue.is_empty()
                || !a.followups.is_empty()
                || a.failed_prompt.is_some()
        })
    }
    pub(crate) fn has_content(&self) -> bool {
        !self.chats.is_empty()
            || !self.history.is_empty()
            || !self.chat_name.is_empty()
            || self.starred
            || self.archived
            || self.has_drafts()
            || self.has_work()
            || !self.library_idle()
    }
    pub(crate) fn wants_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_accounts)
    }
    pub(super) fn revoke_session(&mut self) {
        self.job = None;
        self.review = None;
        self.audio = false;
        self.chain = None;
        self.remaining = 0;
        self.passes = 1;
        self.restored_model = None;
        for turn in &mut self.history {
            turn.shared = true;
        }
        for a in &mut self.chats {
            a.forget_accounts();
        }
    }
    pub(crate) fn forget_accounts(&mut self) {
        self.revoke_session();
        self.connection = None;
        self.other = None;
    }
    pub(crate) fn is_working(&self) -> bool {
        self.sending
    }
    pub(crate) fn tag(&self) -> Option<(&'static str, Color32)> {
        if self.sending {
            Some((
                self.job.as_ref().map_or("Working", |j| j.activity().stage),
                MINT,
            ))
        } else if self.review.is_some() || self.pending.is_some() {
            Some(("Review", AMBER))
        } else if self.error.is_some() {
            Some(("Check", PINK))
        } else if self.unread {
            Some(("Done", ACCENT))
        } else {
            None
        }
    }
    pub(crate) fn indicator(&self) -> Option<Color32> {
        self.all()
            .filter_map(Self::tag)
            .min_by_key(|(_, c)| {
                if *c == PINK {
                    0
                } else if *c == AMBER {
                    1
                } else if *c == MINT {
                    2
                } else {
                    3
                }
            })
            .map(|(_, c)| c)
    }
    pub(crate) fn is_running(&self) -> bool {
        self.sending
    }
    pub(crate) fn needs_attention(&self) -> bool {
        self.pending.is_some() || self.review.is_some() || self.error.is_some() || self.unread
    }
    pub(crate) fn stop_thread(&mut self, id: u64) {
        let a = if self.chat_id == id {
            self
        } else if let Some(found) = self.chats.iter_mut().find(|a| a.chat_id == id) {
            found
        } else {
            return;
        };
        if a.sending {
            a.cancel();
        }
    }
    pub(crate) fn caption(&self) -> &str {
        conversations::caption(
            &self.chat_name,
            &self.history,
            if self.sending {
                &self.sent
            } else {
                &self.prompt
            },
        )
    }
    pub(crate) fn matches_query(&self, filter: &str) -> bool {
        filter.is_empty()
            || self.caption().to_lowercase().contains(filter)
            || self.history.iter().any(|t| {
                t.question.to_lowercase().contains(filter)
                    || t.answer.to_lowercase().contains(filter)
            })
            || self.prompt.to_lowercase().contains(filter)
            || self.sent.to_lowercase().contains(filter)
    }
    pub(crate) fn turn_count(&self) -> usize {
        self.history.len()
    }
    pub(crate) fn archived(&self) -> bool {
        self.archived
    }
    pub(crate) fn relative_time(&self) -> String {
        if self.updated == 0 {
            return String::from("—");
        }
        let age = now().saturating_sub(self.updated);
        match age {
            0..60 => "now".into(),
            60..3600 => format!("{}m", age / 60),
            3600..86400 => format!("{}h", age / 3600),
            _ => format!("{}d", age / 86400),
        }
    }
    pub(crate) fn can_delete(&self) -> bool {
        !self.pinned() && !self.logout && self.library_idle()
    }
    pub(crate) fn list_threads(&self, archived: bool) -> impl Iterator<Item = &Self> {
        [true, false].into_iter().flat_map(move |pin| {
            self.all()
                .filter(move |t| t.archived == archived && t.starred == pin)
        })
    }
    pub(crate) fn edit_thread(&mut self, id: u64, op: ThreadEdit) {
        if self.chat_id != id {
            if let Some(i) = self.chats.iter().position(|t| t.chat_id == id) {
                if matches!(op, ThreadEdit::Delete) {
                    if self.chats[i].can_delete() {
                        self.chats.remove(i);
                    }
                } else {
                    self.chats[i].edit_thread(id, op);
                }
            }
            return;
        }
        match op {
            ThreadEdit::Delete => {
                if self.can_delete() {
                    let mut next = self.chats.pop().unwrap_or_else(|| self.fresh());
                    next.chats = std::mem::take(&mut self.chats);
                    self.exchange(&mut next);
                }
                return;
            }
            ThreadEdit::Rename(name) => self.chat_name = name.trim().chars().take(100).collect(),
            ThreadEdit::Pin => self.starred = !self.starred,
            ThreadEdit::Archive => self.archived = !self.archived,
        }
        self.updated = now();
    }
    pub(crate) fn favorite(&self) -> bool {
        self.starred
    }
    pub(crate) fn detail(&self) -> String {
        let model = self
            .connection
            .as_ref()
            .map(|c| picker::model_name(&c.model))
            .unwrap_or_else(|| self.provider.title().into());
        let scope = match self.permission {
            Permission::AutoEdit => "Auto edit",
            Permission::ReadOnly => "Read only",
            Permission::Review => self.mode.name(),
        };
        format!("{scope} · {model}")
    }
    pub(super) fn set_permission(&mut self, permission: Permission) {
        if self.pinned() {
            return;
        }
        self.permission = permission;
        if permission != Permission::AutoEdit {
            self.passes = 1;
        }
        if permission == Permission::ReadOnly {
            if self.mode == Mode::Edit {
                self.mode = Mode::Ask;
            }
            self.skills.clip_only = false;
        }
    }
    pub(super) fn solo_edit(&self) -> bool {
        self.permission == Permission::AutoEdit
            && self.mode == Mode::Edit
            && !self.audio
            && self.inputs.files.is_empty()
            && !self.skills.clip_only
            && !self.needs_review()
            && self.followups.is_empty()
    }
    pub(super) fn chain_for(&self, r: &Request) -> Option<Chain> {
        (r.attachments.is_empty()
            && !r.audio
            && !r.skills.clip_only
            && !self.needs_review()
            && self.followups.is_empty())
        .then(|| Chain {
            focus: r.focus.clone(),
            track: r.track,
            clip: r.clip,
            note: r.note,
            beat: r.beat,
            skills: r.skills,
        })
    }
    pub(super) fn can_chain(&self) -> bool {
        self.sending && self.chain.is_some()
    }
    pub(super) fn can_steer(&self) -> bool {
        self.job.as_ref().is_some_and(Job::can_steer)
    }
    /// Gives the draft to the reply in progress.
    pub(super) fn steer(&mut self, selection: crate::producer::MessageFocus) {
        let Some(job) = &self.job else { return };
        let text = self.prompt.trim();
        if !text.is_empty() && job.steer(text, selection) {
            self.prompt.clear();
        }
    }
    pub(super) fn enqueue_followup(&mut self, selection: crate::producer::MessageFocus) {
        if self.can_chain() && !self.prompt.trim().is_empty() && self.followups.len() < MAX_DRAFTS {
            self.remaining = 0;
            self.followups
                .push((std::mem::take(&mut self.prompt), selection));
        }
    }
    fn next_instruction(&mut self, changed: bool, scope: &mut Chain) -> Option<String> {
        if !self.followups.is_empty() {
            self.remaining = 0;
            let (text, selection) = self.followups.remove(0);
            scope.focus = selection.focus;
            scope.track = selection.track;
            scope.clip = selection.clip;
            scope.note = selection.note;
            scope.beat = selection.beat;
            return Some(text);
        }
        if !changed || self.remaining == 0 {
            self.remaining = 0;
            return None;
        }
        self.remaining -= 1;
        Some(if self.remaining>0 {
            "Develop the previous edit toward my original goal. Look for a specific opportunity in phrasing, transitions or contrast. Preserve the parts that work. If there is no musical gain, return no edits."
        }else{
            "Check the result against my original request. Check note lengths, register, overlapping parts, transitions and balance using the current project. Fix only clear musical issues. If the result already works, return no edits."
        }.into())
    }
    fn continue_chain(&mut self, project: &Project, changed: bool) {
        let Some(mut scope) = self.chain.take() else {
            return;
        };
        if self.pending.is_some() || self.needs_review() || self.connection.is_none() {
            self.remaining = 0;
            return;
        }
        let Some(mut next) = self.next_instruction(changed, &mut scope) else {
            return;
        };
        let prompts = std::mem::take(&mut self.followups);
        let remaining = self.remaining;
        std::mem::swap(&mut self.prompt, &mut next);
        let track = scope.track.min(project.tracks.len().saturating_sub(1));
        let clip = scope
            .clip
            .filter(|&i| project.tracks.get(track).is_some_and(|t| i < t.clips.len()));
        let note = scope
            .note
            .filter(|&i| clip.is_some_and(|c| i < project.tracks[track].clips[c].notes.len()));
        self.request(Request {
            attachments: vec![],
            focus: scope.focus,
            project: project.clone(),
            track,
            clip,
            note,
            beat: scope.beat,
            skills: scope.skills,
            audio: false,
            ask: self.mode != Mode::Edit,
            prompt: self.prompt.clone(),
            history: vec![],
            conversation: None,
        });
        self.remaining = remaining;
        self.followups = prompts;
        self.prompt = next;
    }
    fn poll_one(&mut self, ctx: &Context, visible: bool) -> bool {
        if !visible && self.inputs.recording() {
            self.inputs.cancel();
        }
        self.inputs.poll(ctx, &mut self.prompt, &mut self.error);
        self.poll_accounts(ctx);
        let was_sending = self.sending;
        let was_busy = self.busy();
        if was_busy {
            self.poll(ctx);
        }
        let finished = was_busy && !self.busy();
        if finished && was_sending {
            self.updated = now();
        }
        if finished && was_sending && !visible {
            self.unread = true;
        }
        finished
    }
    /// The UI thread is the sole writer of a project. Commit at most one new
    /// version per pass, then have sibling results land on top of it.
    pub(crate) fn drive(
        &mut self,
        ctx: &Context,
        project: &mut Project,
        history: &mut History,
        selection: Selection,
        visible: bool,
        can_edit: bool,
    ) -> (bool, bool) {
        let transferring = !self.library_idle();
        self.poll_library();
        let mut updated = self.poll_one(ctx, visible) || (transferring && self.library_idle());
        for a in &mut self.chats {
            updated |= a.poll_one(ctx, false);
        }
        if visible && self.unread {
            self.unread = false;
            updated = true;
        }
        let mut author = None;
        let repo = self
            .repo
            .get_or_insert_with(|| history.versions.repo())
            .clone();
        for a in &mut self.chats {
            a.repo = Some(repo.clone());
        }
        let process = |a: &mut Self,
                       project: &mut Project,
                       history: &mut History,
                       author: &mut Option<u64>| {
            if !a.ready || author.is_some() {
                return;
            }
            if !can_edit && a.permission == Permission::AutoEdit {
                return;
            }
            a.ready = false;
            if a.permission == Permission::AutoEdit
                && a.mode == Mode::Edit
                && let Some(mut proposal) = a.pending.take()
            {
                if proposal.project.name == proposal.base.name {
                    // It may have been renamed in the cloud meanwhile.
                    proposal.project.name.clone_from(&project.name);
                }
                if std::mem::take(&mut a.outdated) {
                    proposal.rebase(project);
                    if let Some(turn) = a.history.last_mut()
                        && let Some(note) = proposal.checks.last()
                    {
                        turn.answer.push_str(&format!("\n\n{note}"));
                    }
                }
                if let Err(e) = proposal.project.validate() {
                    a.fail(format!("Could not apply changes · {e}"));
                    return;
                }
                crate::files::compact(&mut proposal.project);
                crate::producer::actions::branch_first(
                    &mut proposal.actions,
                    &mut history.versions,
                    project,
                );
                a.commands.append(&mut proposal.actions);
                if proposal.project != *project {
                    a.checkpoint_turn(project, &proposal, history);
                    history.versions.edit(project, &proposal.project, None);
                    history.record(
                        std::mem::replace(project, proposal.project),
                        selection,
                        false,
                    );
                    *author = Some(a.chat_id);
                }
                if let Some(turn) = a.history.last_mut()
                    && !proposal.changes.is_empty()
                {
                    turn.answer
                        .push_str("\n\nApplied automatically · one undo step");
                }
            }
            a.continue_chain(project, author.is_some());
        };
        process(self, project, history, &mut author);
        for a in &mut self.chats {
            process(a, project, history, &mut author);
        }
        if let Some(id) = author {
            if self.chat_id != id {
                self.expire();
            }
            for a in &mut self.chats {
                if a.chat_id != id {
                    a.expire();
                }
            }
            ctx.request_repaint();
            return (true, true);
        }
        (false, updated)
    }
}

// Session restoration never persists provider handles, audio, executable changes,
// or permission to send requests. An interrupted run becomes a draft.
#[derive(Serialize, Deserialize)]
pub(crate) struct Archive {
    version: u8,
    threads: Vec<Saved>,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    producer_notes: String,
    #[serde(default)]
    history_thread: Option<u64>,
    chat: Conversation,
    read_only: bool,
    #[serde(default)]
    review: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    updated: u64,
    unread: bool,
    google: bool,
    mode: Mode,
    route: Option<(String, Option<String>)>,
    focus: Option<usize>,
    style: Option<usize>,
    stopped: Option<String>,
    followups: Vec<String>,
}
impl Producer {
    pub(crate) fn stamp(&self) -> u64 {
        // Constant cost with respect to transcript length. Only the active
        // composer changes on keyboard input. Worker completions mark separately.
        let mut h = DefaultHasher::new();
        (
            self.chat_id,
            self.chats.len(),
            self.history.len(),
            self.starred,
            self.archived,
            self.permission as u8,
            self.mode as u8,
            self.provider == Provider::Google,
            self.skills.focus,
            self.skills.style,
        )
            .hash(&mut h);
        (
            &self.prompt,
            &self.queue,
            self.followups.len(),
            &self.chat_name,
            &self.sent,
            &self.failed_prompt,
            self.pending.is_some(),
        )
            .hash(&mut h);
        for (text, _) in &self.followups {
            text.hash(&mut h);
        }
        if let Some(c) = &self.connection {
            (&c.model, &c.effort).hash(&mut h);
        }
        h.finish()
    }
    pub(crate) fn archive(&self) -> Option<Archive> {
        if !self.has_content() {
            return None;
        }
        Some(Archive {
            version: 1,
            threads: self
                .all()
                .map(|a| {
                    let mut chat = a.snapshot();
                    if a.pending.is_some()
                        && let Some(last) = chat.history.last_mut()
                    {
                        last.answer.push_str(
                            "\n\nThe preview was not saved. Retry to generate a new one.",
                        );
                    }
                    Saved {
                        producer_notes: a.producer_notes.clone(),
                        history_thread: a.history_thread,
                        chat,
                        read_only: a.permission == Permission::ReadOnly,
                        review: a.permission == Permission::Review,
                        starred: a.starred,
                        archived: a.archived,
                        updated: a.updated,
                        unread: a.unread,
                        google: a.provider == Provider::Google,
                        mode: a.mode,
                        route: a
                            .connection
                            .as_ref()
                            .map(|c| (c.model.clone(), c.effort.clone()))
                            .or_else(|| a.restored_model.clone()),
                        focus: a.skills.focus,
                        style: a.skills.style,
                        stopped: if a.sending {
                            Some(a.recovery_prompt())
                        } else {
                            a.failed_prompt.clone()
                        },
                        followups: a.followups.iter().map(|(s, _)| s.clone()).collect(),
                    }
                })
                .collect(),
        })
    }
    pub(crate) fn load_threads(&mut self, data: Archive) -> anyhow::Result<()> {
        anyhow::ensure!(
            data.version == 1 && !data.threads.is_empty(),
            "Unknown Producer history version"
        );
        let mut loaded = Vec::with_capacity(data.threads.len());
        for mut record in data.threads {
            conversations::validate_chat(&record.chat)?;
            anyhow::ensure!(
                record.followups.len() <= MAX_DRAFTS
                    && record
                        .followups
                        .iter()
                        .all(|p| p.chars().count() <= MAX_PROMPT_CHARS)
                    && record
                        .stopped
                        .as_ref()
                        .is_none_or(|s| s.chars().count() <= MAX_PROMPT_CHARS),
                "Invalid saved draft"
            );
            let mut a = self.fresh();
            anyhow::ensure!(
                record.producer_notes.len() <= 2048,
                "Invalid Producer notes"
            );
            a.producer_notes = record.producer_notes;
            if record.google != (a.provider == Provider::Google) {
                std::mem::swap(&mut a.connection, &mut a.other);
                a.provider = if record.google {
                    Provider::Google
                } else {
                    Provider::OpenAI
                };
            }
            a.history_thread = record.history_thread;
            a.restored_model = record.route;
            a.select_restored_model();
            a.starred = record.starred;
            a.archived = record.archived;
            a.updated = record.updated;
            a.unread = record.unread;
            a.skills.focus = record.focus.filter(|i| *i < TASKS.len());
            a.skills.style = record.style.filter(|i| *i < STYLES.len());
            a.mode = record.mode;
            a.set_permission(if record.read_only {
                Permission::ReadOnly
            } else if record.review {
                Permission::Review
            } else {
                Permission::default()
            });
            a.chat_name = record.chat.title;
            if a.chat_name.is_empty()
                && let Some(first) = record.chat.history.first()
            {
                a.chat_name = conversations::short_title(&first.question);
            }
            a.prompt = record.chat.draft;
            a.queue = record.chat.queue;
            a.followups = record
                .followups
                .into_iter()
                .map(|s| (s, Default::default()))
                .collect();
            a.failed_prompt = record.stopped;
            if a.failed_prompt.is_some() {
                a.error = Some("Previous request stopped. Restore the draft to try again.".into());
            }
            for turn in &mut record.chat.history {
                turn.shared = true;
            }
            a.history = record.chat.history;
            loaded.push(a);
        }
        // The user may already have typed while the disk read was in flight.
        if !self.has_content() && !self.busy() {
            let mut first = loaded.remove(0);
            self.exchange(&mut first);
        }
        self.chats.extend(loaded);
        Ok(())
    }
    pub(crate) fn example_threads(&mut self) {
        self.example();
        self.chat_name = "Widen the chorus".into();
        self.starred = true;
        let mut other = self.fresh();
        other.example_busy();
        other.chat_name = "Pocket for the second verse".into();
        other.permission = Permission::AutoEdit;
        self.chats.push(other);
        let mut last = self.fresh();
        last.chat_name = "Where should the bridge go?".into();
        last.mode = Mode::Plan;
        last.unread = true;
        self.chats.push(last);
    }
}
