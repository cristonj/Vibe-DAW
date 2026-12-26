//! Each live thread owns its transport, drafts and the edits it is making. Only the
//! foreground thread holds the preferences writer. Switching never drops a job.
use super::*;
use crate::model::{History, Selection};
use crate::producer::memory;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// What the turn in progress already put in the song.
pub(super) struct Landed {
    turn: u64,
    /// The song just before the turn's first edit.
    start: Project,
    /// The draft those edits came from. The next one lands by its difference.
    pub(super) draft: Project,
    conflicts: Vec<String>,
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

#[derive(Clone, Default)]
pub(super) struct Chain {
    focus: crate::producer::EditorFocus,
    track: usize,
    clip: Option<usize>,
    note: Option<usize>,
    beat: f32,
    screen: String,
    skills: Skills,
}

impl Producer {
    pub(crate) fn fresh(&self) -> Self {
        Self {
            chat_id: next_id(),
            updated: now(),
            provider: self.provider,
            connection: self.connection.clone(),
            accounts: self.accounts.clone(),
            prefs: self.prefs.clone(),
            mode: self.mode,
            memory: self.memory.clone(),
            skills: Skills {
                clip_only: false,
                ..self.skills
            },
            ..Self::default()
        }
    }
    pub(crate) fn exchange(&mut self, next: &mut Self) {
        // Sound for a card that is about to leave the screen would start unasked.
        self.listening.cancel();
        // Prefer the thread's own route. Pick up any account first connected in
        // another tab, without replacing a pinned request's model or effort.
        if !next.busy() {
            for p in Provider::ALL {
                let i = slot(p);
                let source = if p == self.provider {
                    &self.connection
                } else {
                    &self.accounts[i]
                };
                let target = if p == next.provider {
                    &mut next.connection
                } else {
                    &mut next.accounts[i]
                };
                if target.is_none() {
                    target.clone_from(source);
                }
            }
            next.select_restored_model();
        }
        std::mem::swap(&mut self.settings, &mut next.settings);
        std::mem::swap(&mut self.prefs, &mut next.prefs);
        std::mem::swap(self, next);
        self.unread = false;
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
    /// The song before the edits that just landed, from whichever thread made them.
    pub(crate) fn take_replaced(&mut self) -> Option<Project> {
        let newest = self.replaced.take();
        self.chats
            .iter_mut()
            .filter_map(|a| a.replaced.take())
            .last()
            .or(newest)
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
        self.all().any(|a| a.sending || a.pending.is_some())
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
    /// Accounts that went away since the last call.
    pub(crate) fn take_left(&mut self) -> Vec<Provider> {
        std::mem::take(&mut self.left)
    }
    /// Lets go of one provider's account in every thread of this song. Threads that use
    /// another provider keep working.
    pub(crate) fn drop_account(&mut self, p: Provider) {
        self.drop_own_account(p);
        for a in &mut self.chats {
            a.drop_own_account(p);
        }
    }
    fn drop_own_account(&mut self, p: Provider) {
        self.accounts[slot(p)] = None;
        if self.provider != p {
            return;
        }
        if self.sending {
            self.fail(format!("Stopped. {} was disconnected.", p.title()));
        } else {
            self.error = None;
        }
        // Back on the same model once someone signs in again.
        let had = self.connection.take().map(|c| (c.model, c.effort));
        self.restored_model = had.or(self.restored_model.take());
        self.audio = false;
        self.chain = None;
    }
    /// Whether a thread finished or asked something while nobody was looking at it.
    pub(crate) fn take_call(&mut self) -> bool {
        let own = std::mem::take(&mut self.calls);
        let mut others = false;
        for a in &mut self.chats {
            others |= std::mem::take(&mut a.calls);
        }
        own | others
    }
    /// How many threads of this song a provider is answering right now.
    pub(crate) fn working_on(&self, p: Provider) -> usize {
        let on = |a: &&Self| a.sending && a.provider == p;
        self.all().filter(on).count()
    }
    pub(crate) fn tag(&self) -> Option<(&'static str, Status)> {
        if self.question().is_some() {
            Some(("Has a question", Status::Asks))
        } else if self.sending {
            let stage = self.job.as_ref().map_or("Working", |j| j.activity().stage);
            Some((stage, Status::Works))
        } else if self.error.is_some() {
            Some(("Stopped", Status::Stopped))
        } else if self.unread {
            Some(("Done", Status::Done))
        } else {
            None
        }
    }
    /// The most pressing state of all its threads.
    pub(crate) fn indicator(&self) -> Option<Status> {
        self.all().filter_map(Self::tag).map(|(_, s)| s).min()
    }
    pub(crate) fn is_running(&self) -> bool {
        self.sending
    }
    pub(crate) fn needs_attention(&self) -> bool {
        self.error.is_some() || self.unread || self.question().is_some()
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
        age(self.updated)
    }
    pub(crate) fn updated(&self) -> u64 {
        self.updated
    }
    /// Stands still until somebody answers.
    pub(crate) fn waits(&self) -> bool {
        self.question().is_some()
    }
    /// The open thread a saved summary was made from.
    pub(crate) fn find_brief(&self, brief: &Brief) -> Option<u64> {
        let same = |t: &&Self| t.updated == brief.updated;
        self.all()
            .find(|t| same(t) && t.caption().trim() == brief.title)
            .or_else(|| self.all().find(same))
            .map(|t| t.chat_id)
    }
    pub(crate) fn can_delete(&self) -> bool {
        !self.pinned() && self.library_idle()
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
        self.connection
            .as_ref()
            .map(|c| picker::model_name(&c.model))
            .unwrap_or_else(|| self.provider.title().into())
    }
    pub(super) fn chain_for(&self, r: &Request) -> Chain {
        Chain {
            focus: r.focus.clone(),
            track: r.track,
            clip: r.clip,
            note: r.note,
            beat: r.beat,
            screen: r.screen.clone(),
            skills: r.skills,
        }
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
            self.followups
                .push((std::mem::take(&mut self.prompt), selection));
        }
    }
    fn continue_chain(&mut self, project: &Project) {
        let Some(mut scope) = self.chain.take() else {
            return;
        };
        if self.connection.is_none() || self.followups.is_empty() {
            return;
        }
        let (mut next, selection) = self.followups.remove(0);
        scope.focus = selection.focus;
        scope.track = selection.track;
        scope.clip = selection.clip;
        scope.note = selection.note;
        scope.beat = selection.beat;
        scope.screen = selection.screen;
        let prompts = std::mem::take(&mut self.followups);
        std::mem::swap(&mut self.prompt, &mut next);
        let track = scope.track.min(project.tracks.len().saturating_sub(1));
        let clip = scope
            .clip
            .filter(|&i| project.tracks.get(track).is_some_and(|t| i < t.clips.len()));
        let note = scope
            .note
            .filter(|&i| clip.is_some_and(|c| i < project.tracks[track].clips[c].notes.len()));
        self.request_with_label(
            Request {
                attachments: vec![],
                focus: scope.focus,
                project: project.clone(),
                track,
                clip,
                note,
                beat: scope.beat,
                screen: scope.screen,
                skills: scope.skills,
                audio: false,
                ask: self.mode != Mode::Edit,
                prompt: self.prompt.clone(),
                history: vec![],
                conversation: None,
            },
            selection.label,
        );
        self.followups = prompts;
        self.prompt = next;
    }
    /// The song with a draft's edits in it, given the draft or song they were made on.
    fn merged(
        &self,
        base: &Project,
        mut draft: Project,
        project: &Project,
    ) -> anyhow::Result<(Project, Vec<String>)> {
        let mut conflicts = vec![];
        if draft.name == base.name {
            // It may have been renamed in the cloud meanwhile.
            draft.name.clone_from(&project.name);
        }
        if self.outdated {
            let mut base = base.clone();
            base.name.clone_from(&project.name);
            let (song, report) = crate::versions::land(&base, &draft, project);
            draft = song;
            conflicts = report.conflicts;
        }
        draft.validate()?;
        crate::files::compact(&mut draft);
        settle_colors(project, &mut draft);
        Ok((draft, conflicts))
    }
    /// Makes `song` the project, as part of this turn's one undo step.
    fn place(
        &mut self,
        project: &mut Project,
        history: &mut History,
        selection: Selection,
        song: Project,
    ) -> &mut Landed {
        let landed = self.landed.get_or_insert_with(|| {
            history.finish();
            history.versions.begin_turn(project);
            Landed {
                turn: crate::model::ObjectId::new().0,
                start: project.clone(),
                draft: Project::default(),
                conflicts: vec![],
            }
        });
        let old = std::mem::replace(project, song);
        self.replaced = Some(old.clone());
        history.record_turn(old, selection, landed.turn);
        landed
    }
    /// Lands what Producer changed since the last time, while it keeps working.
    fn land_draft(
        &mut self,
        project: &mut Project,
        history: &mut History,
        selection: Selection,
        draft: Project,
    ) -> bool {
        let Some(base) = self
            .landed
            .as_ref()
            .map(|l| &l.draft)
            .or(self.asked.as_ref())
        else {
            return false;
        };
        if *base == draft {
            return false;
        }
        // Anything wrong here comes up again, and is reported, when the reply is complete.
        let Ok((song, conflicts)) = self.merged(base, draft.clone(), project) else {
            return false;
        };
        if song == *project {
            return false;
        }
        let landed = self.place(project, history, selection, song);
        landed.draft = draft;
        landed.conflicts.extend(conflicts);
        let turn = landed.turn;
        let author = self.author(turn);
        let summary = crate::versions::LANDING.into();
        history.versions.land(author, summary, project);
        true
    }
    /// Lands the rest of a finished turn and saves it as one version.
    fn land_reply(
        &mut self,
        project: &mut Project,
        history: &mut History,
        selection: Selection,
        mut proposal: Proposal,
    ) -> anyhow::Result<bool> {
        let base = self.landed.as_ref().map_or(&proposal.base, |l| &l.draft);
        let (song, mut conflicts) = self.merged(base, proposal.project, project)?;
        // The edits below belong to the reply's own version, on a branch it asked for.
        history.versions.end_turn();
        crate::producer::actions::branch_first(
            &mut proposal.actions,
            &mut history.versions,
            project,
        );
        self.commands.append(&mut proposal.actions);
        let changed = song != *project;
        if changed {
            self.place(project, history, selection, song);
        }
        let Some(mut landed) = self.landed.take() else {
            return Ok(false);
        };
        if landed.start == *project {
            // It staged its ideas as versions and left the song alone.
            history.forget_turn(landed.turn);
            return Ok(changed);
        }
        conflicts.splice(0..0, std::mem::take(&mut landed.conflicts));
        let author = self.author(landed.turn);
        history.versions.proposal = Some((author, proposal.message));
        history.versions.edit(&landed.start, project, None);
        if let Some(turn) = self.history.last_mut() {
            turn.work.applied(&landed.start, project, landed.turn);
            if let Some(first) = conflicts.first() {
                let n = conflicts.len();
                let s = if n == 1 { "" } else { "s" };
                turn.answer.push_str(&format!(
                    "\n\nCombined with the edits made meanwhile · {n} conflict{s} · {first}"
                ));
            }
        }
        Ok(changed)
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
        self.calls |= finished && was_sending && self.followups.is_empty();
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
            if author.is_some() || !can_edit {
                return;
            }
            if a.sending {
                if let Some(draft) = a.draft.take()
                    && a.land_draft(project, history, selection, draft)
                {
                    *author = Some(a.chat_id);
                }
                return;
            }
            if let Some(proposal) = a.pending.take() {
                match a.land_reply(project, history, selection, proposal) {
                    Ok(true) => *author = Some(a.chat_id),
                    Ok(false) => {}
                    Err(e) => a.fail(format!("Could not apply changes · {e}")),
                }
            }
            if a.landed.take().is_some() {
                // Stopped partway. What it finished stays, as a version of its own.
                history.versions.flush();
            }
            if std::mem::take(&mut a.ready) {
                a.outdated = false;
                a.continue_chain(project);
            }
        };
        process(self, project, history, &mut author);
        for a in &mut self.chats {
            process(a, project, history, &mut author);
        }
        updated |= self.pin_cards(&history.versions);
        for a in &mut self.chats {
            updated |= a.pin_cards(&history.versions);
        }
        updated |= self.settle_cards(history);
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

fn age(updated: u64) -> String {
    if updated == 0 {
        return String::new();
    }
    let age = now().saturating_sub(updated);
    match age {
        0..60 => "now".into(),
        60..3600 => format!("{}m", age / 60),
        3600..86400 => format!("{}h", age / 3600),
        _ => format!("{}d", age / 86400),
    }
}
/// What the thread list shows of a thread whose project is closed.
#[derive(Clone)]
pub(crate) struct Brief {
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) updated: u64,
    pub(crate) starred: bool,
    pub(crate) archived: bool,
    pub(crate) unread: bool,
    pub(crate) stopped: bool,
    /// Lowercase text to search in.
    words: String,
}
/// Enough to find a thread by what was said, without keeping whole histories.
const BRIEF_BYTES: usize = 64 * 1024;
impl Brief {
    pub(crate) fn age(&self) -> String {
        age(self.updated)
    }
    pub(crate) fn matches(&self, needle: &str) -> bool {
        self.words.contains(needle)
    }
}
impl Archive {
    pub(crate) fn briefs(&self) -> Vec<Brief> {
        self.threads
            .iter()
            .map(|t| {
                let title = conversations::caption(&t.chat.title, &t.chat.history, &t.chat.draft)
                    .trim()
                    .to_owned();
                let mut words = title.to_lowercase();
                for turn in t.chat.history.iter().rev() {
                    for text in [&turn.question, &turn.answer] {
                        words.push('\n');
                        words.push_str(&text.to_lowercase());
                    }
                    if words.len() > BRIEF_BYTES {
                        break;
                    }
                }
                Brief {
                    title,
                    detail: t.route.as_ref().map_or_else(
                        || t.provider.title().into(),
                        |(model, _)| picker::model_name(model),
                    ),
                    updated: t.updated,
                    starred: t.starred,
                    archived: t.archived,
                    unread: t.unread,
                    stopped: t.stopped.is_some(),
                    words,
                }
            })
            .collect()
    }
}
// Session restoration never persists provider handles, audio, executable changes,
// or permission to send requests. An interrupted run becomes a draft.
#[derive(Serialize, Deserialize)]
pub(crate) struct Archive {
    version: u8,
    threads: Vec<Saved>,
    /// What Cue wrote down about the song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    memory: memory::Notes,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    /// One text per thread up to 0.12. The song's memory has it now.
    #[serde(default, skip_serializing)]
    producer_notes: String,
    #[serde(default)]
    history_thread: Option<u64>,
    chat: Conversation,
    /// Threads had permissions through 0.8. Those releases still need this key.
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    updated: u64,
    unread: bool,
    #[serde(alias = "google")]
    provider: Provider,
    mode: Mode,
    route: Option<(String, Option<String>)>,
    focus: Option<usize>,
    style: Option<usize>,
    stopped: Option<String>,
    followups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    followup_focus: Vec<crate::producer::MessageFocus>,
}
impl Producer {
    /// What Cue wrote down about this song.
    pub(crate) fn notes(&self) -> std::sync::MutexGuard<'_, memory::Notes> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Everything Cue wrote down that applies here.
    pub(crate) fn remembered(&self) -> memory::Notes {
        let mut all = memory::shared();
        all.extend(self.notes().iter().cloned());
        all
    }
    pub(crate) fn forget(&mut self, note: &memory::Note) {
        let memory = memory::Memory {
            song: self.memory.clone(),
            ..Default::default()
        };
        if let Err(e) = memory.save(note.about, &note.name, "") {
            self.error = Some(format!("{e:#}"));
        }
    }
    /// This song's other conversations, newest first, for Cue to look back at.
    pub(super) fn earlier(&self) -> Vec<memory::Chat> {
        let short = |s: &str, most: usize| -> String { s.chars().take(most).collect() };
        let mut others: Vec<_> = self
            .chats
            .iter()
            .filter(|t| !t.history.is_empty())
            .collect();
        others.sort_by_key(|t| std::cmp::Reverse(t.updated));
        let chat = |t: &&Self| memory::Chat {
            title: conversations::caption(&t.chat_name, &t.history, "")
                .trim()
                .into(),
            text: t.history[t.history.len().saturating_sub(4)..]
                .iter()
                .map(|h| {
                    format!(
                        "They: {}\nYou: {}",
                        short(&h.question, 400),
                        short(&h.answer, 800)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        };
        others.iter().take(10).map(chat).collect()
    }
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
            self.mode as u8,
            self.provider,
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
        )
            .hash(&mut h);
        for (text, focus) in &self.followups {
            (text, &focus.label).hash(&mut h);
        }
        if let Some(c) = &self.connection {
            (&c.model, &c.effort).hash(&mut h);
        }
        for note in self.notes().iter() {
            (&note.name, &note.text).hash(&mut h);
        }
        h.finish()
    }
    pub(crate) fn archive(&self) -> Option<Archive> {
        if !self.has_content() {
            return None;
        }
        Some(Archive {
            version: 1,
            memory: self.notes().clone(),
            threads: self
                .all()
                .map(|a| Saved {
                    producer_notes: String::new(),
                    history_thread: a.history_thread,
                    chat: a.snapshot(),
                    read_only: false,
                    starred: a.starred,
                    archived: a.archived,
                    updated: a.updated,
                    unread: a.unread,
                    provider: a.provider,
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
                    followup_focus: a.followups.iter().map(|(_, f)| f.clone()).collect(),
                })
                .collect(),
        })
    }
    pub(crate) fn load_threads(&mut self, data: Archive) -> anyhow::Result<()> {
        anyhow::ensure!(
            data.version == 1 && !data.threads.is_empty(),
            "Unknown Cue history version"
        );
        memory::check(&data.memory)?;
        self.notes().extend(data.memory);
        let mut loaded = Vec::with_capacity(data.threads.len());
        for record in data.threads {
            conversations::validate_chat(&record.chat)?;
            anyhow::ensure!(
                record.followups.len() <= MAX_DRAFTS
                    && record.followup_focus.len() <= MAX_DRAFTS
                    && record.followup_focus.iter().all(|f| f.label.len() <= 512)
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
            if !record.producer_notes.is_empty() {
                let title = record.chat.title.trim();
                let title = if title.is_empty() { "plan" } else { title };
                self.notes()
                    .push(memory::Note::song(title, &record.producer_notes));
            }
            a.switch_route(record.provider);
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
            a.chat_name = record.chat.title;
            if a.chat_name.is_empty()
                && let Some(first) = record.chat.history.first()
            {
                a.chat_name = conversations::short_title(&first.question);
            }
            a.prompt = record.chat.draft;
            a.queue = record.chat.queue;
            let mut focuses = record.followup_focus.into_iter();
            a.followups = record
                .followups
                .into_iter()
                .map(|s| (s, focuses.next().unwrap_or_default()))
                .collect();
            a.failed_prompt = record.stopped;
            if a.failed_prompt.is_some() {
                a.error = Some("Previous request stopped. Restore the draft to try again.".into());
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
    /// Threads working on the same song, named as `title=model;title=model`.
    /// The first `done` of them have finished.
    pub(crate) fn example_team(&mut self, team: &str, done: usize) {
        self.example();
        let mut threads: Vec<_> = team
            .split(';')
            .enumerate()
            .map(|(i, row)| {
                let (title, model) = row.split_once('=').unwrap_or((row, "gemini-4-neon"));
                let mut t = self.fresh();
                t.example_busy();
                t.chat_name = title.into();
                if let Some(c) = &mut t.connection {
                    c.model = model.into();
                }
                t.sending = i >= done;
                t.unread = i < done;
                t
            })
            .collect();
        std::mem::swap(self, &mut threads[0]);
        threads.remove(0);
        self.chats.extend(threads);
    }
    pub(crate) fn example_threads(&mut self) {
        self.example();
        self.chat_name = "Widen the chorus".into();
        self.starred = true;
        let mut other = self.fresh();
        other.example_busy();
        other.chat_name = "Pocket for the second verse".into();
        self.chats.push(other);
        let mut last = self.fresh();
        last.chat_name = "Where should the bridge go?".into();
        last.mode = Mode::Plan;
        last.unread = true;
        self.chats.push(last);
    }
}
