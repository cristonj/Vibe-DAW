//! One audio device and one project library per window. Switching moves the
//! selected document into the existing editor. Inactive documents have no UI
//! layout or audio work, but their Producer channels continue to be serviced.
use super::thread_store::{Key as ProjectKey, Store};
use super::*;
use crate::panel::Archive;
use std::time::Instant;
pub(super) mod recovery;

#[derive(Default)]
struct Memory {
    stamp: Option<recovery::Stamp>,
    key: Option<ProjectKey>,
    loading: Option<Receiver<Result<Option<Archive>>>>,
    due: Option<Instant>,
}
impl Memory {
    fn mark(&mut self) {
        if self.key.is_some() {
            self.due = Some(Instant::now() + Duration::from_millis(350));
        }
    }
    fn flush(&mut self, store: &Store<Archive>, a: &Producer) {
        if self.due.is_some()
            && self.loading.is_none()
            && let Some(k) = &self.key
        {
            store.save(k.clone(), a.archive());
            self.due = None;
        }
    }
    fn tick(&mut self, store: &Store<Archive>, a: &mut Producer, ctx: &Context) -> Result<()> {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(40));
                    return Ok(());
                }
                result => {
                    self.loading = None;
                    if let Some(archive) = result?? {
                        a.load_threads(archive)?;
                    }
                    ctx.request_repaint();
                }
            }
        }
        if let Some(due) = self.due {
            let delay = due.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                self.flush(store, a);
            } else {
                ctx.request_repaint_after(delay);
            }
        }
        Ok(())
    }
}
pub(super) struct Workspace {
    recovery: recovery::Recovery,
    parked: Vec<Session>,
    // Closed tabs keep only their layout. Never retain a song, chat or audio here.
    layouts: std::collections::VecDeque<(ProjectKey, Floating)>,
    // Creation is a workspace action. Keep document histories with their tabs.
    created: std::collections::HashMap<u64, u64>,
    restore: Vec<(u64, usize, Session)>,
    active: usize,
    pub(super) id: u64,
    next_id: u64,
    pub(super) store: Store<Archive>,
    memory: Memory,
    pub(super) sidebar: super::thread_browser::Sidebar,
    pub(super) browser: bool,
    pub(super) closed: closed_threads::ClosedProjects,
    pub(super) switched: bool,
}
impl Workspace {
    /// A close or save is waiting for the recovery copies.
    pub(super) fn recovering(&self) -> bool {
        self.recovery.waiting()
    }
    pub(super) fn new(capture: bool) -> Self {
        Self {
            recovery: recovery::Recovery::default(),
            parked: vec![],
            layouts: Default::default(),
            created: Default::default(),
            restore: vec![],
            active: 0,
            id: 0,
            next_id: 1,
            store: Store::new(capture),
            memory: Memory::default(),
            sidebar: Default::default(),
            browser: false,
            closed: Default::default(),
            switched: false,
        }
    }
    fn offset(&self, n: usize) -> usize {
        n - usize::from(n > self.active)
    }
}
struct Session {
    id: u64,
    memory: Memory,
    cloud: projects::Binding,
    project: Project,
    baseline: Option<Project>,
    path: Option<PathBuf>,
    dirty: bool,
    history: History,
    producer: Producer,
    beat: f32,
    play_origin: f32,
    status: String,
    track: usize,
    clip: Option<usize>,
    picked: Picked,
    note: Option<usize>,
    notes_selected: std::collections::BTreeSet<usize>,
    clips_selected: std::collections::BTreeSet<(usize, usize)>,
    floating: Floating,
    selected_range: Option<(f32, f32)>,
    selected_cue: usize,
    dock: Dock,
    lane: crate::automation::LaneEditor,
    inserts: inserts::Inserts,
    snap: crate::editor::Snap,
    zoom: f32,
    pitch_top: i32,
    velocity: f32,
    length: f32,
    roll_focus: bool,
    drum_lanes: Vec<(u8, String)>,
}
impl Session {
    fn new(id: u64, project: Project, path: Option<PathBuf>, producer: Producer) -> Self {
        let baseline = Some(project.clone());
        let clip = project
            .tracks
            .first()
            .and_then(|t| (!t.clips.is_empty()).then_some(0));
        Self {
            id,
            memory: Memory::default(),
            cloud: Default::default(),
            project,
            baseline,
            path,
            dirty: false,
            history: History::default(),
            floating: Floating::new(&producer),
            producer,
            beat: 0.,
            play_origin: 0.,
            status: String::new(),
            track: 0,
            clip,
            picked: Picked::Nothing,
            note: None,
            notes_selected: Default::default(),
            clips_selected: Default::default(),
            selected_range: None,
            selected_cue: 0,
            dock: Dock::Editor,
            lane: Default::default(),
            inserts: Default::default(),
            snap: crate::editor::Snap::SIXTEENTH,
            zoom: 1.,
            pitch_top: 65,
            velocity: 0.76,
            length: 0.5,
            roll_focus: true,
            drum_lanes: vec![],
        }
    }
    fn exchange(&mut self, studio: &mut Studio) {
        use std::mem::swap;
        swap(&mut self.id, &mut studio.workspace.id);
        swap(&mut self.memory, &mut studio.workspace.memory);
        studio.projects.exchange(&mut self.cloud);
        studio.producer.exchange(&mut self.producer);
        macro_rules! exchange { ($($k:ident),*)=>{$(swap(&mut self.$k,&mut studio.$k);)*} }
        exchange!(
            project,
            baseline,
            path,
            dirty,
            history,
            beat,
            play_origin,
            status,
            track,
            clip,
            picked,
            note,
            notes_selected,
            clips_selected,
            floating,
            selected_range,
            selected_cue,
            dock,
            lane,
            inserts,
            snap,
            zoom,
            pitch_top,
            velocity,
            length,
            roll_focus,
            drum_lanes
        );
        studio.floating.refresh(&studio.producer);
        studio.meters.clear();
        studio.heard.clear();
        studio.glow = Default::default();
        studio.section = None;
        studio.playing = false;
        studio.scrubbing = None;
        studio.tracks_selected.clear();
        studio.cues_selected.clear();
        studio.drag = None;
        studio.last_status.clear();
        studio.status_until = None;
        studio.focus_prompt = false;
        studio.workspace.switched = true;
        studio.sync();
    }
}
impl Studio {
    pub(crate) fn project_index(&self) -> usize {
        self.workspace.active
    }
    pub(crate) fn project_count(&self) -> usize {
        self.workspace.parked.len() + 1
    }
    /// The open song in front, as an ID that outlives reordering.
    pub(crate) fn tab(&self) -> u64 {
        self.workspace.id
    }
    pub(crate) fn has_tab(&self, id: u64) -> bool {
        self.workspace.id == id || self.workspace.parked.iter().any(|s| s.id == id)
    }
    pub(super) fn project_version(&self, index: usize) -> &str {
        let history = if index == self.workspace.active {
            &self.history
        } else {
            &self.workspace.parked[self.workspace.offset(index)].history
        };
        &history.versions.status.current
    }
    /// The active document lives in Studio. Move its gap in the parked list
    /// without exchanging sessions or interrupting the audio device.
    pub(super) fn move_tab(&mut self, from: usize, to: usize) {
        if from == to || from >= self.project_count() || to >= self.project_count() {
            return;
        }
        let w = &mut self.workspace;
        if from == w.active {
            w.active = to;
            return;
        }
        let tab = w.parked.remove(w.offset(from));
        w.active -= usize::from(from < w.active);
        w.active += usize::from(to <= w.active);
        w.parked.insert(w.offset(to), tab);
    }

    pub(super) fn recent_titles(&self) -> std::collections::HashMap<PathBuf, String> {
        let mut titles = self.projects.recent.titles.clone();
        for tab in &self.workspace.parked {
            if let Some(path) = &tab.path {
                titles.insert(path.clone(), tab.project.name.clone());
            }
        }
        if let Some(path) = &self.path {
            titles.insert(path.clone(), self.project.name.clone());
        }
        titles
    }
    pub(crate) fn project_at(&self, index: usize) -> (&Project, &Producer, bool) {
        if index == self.workspace.active {
            (&self.project, &self.producer, self.dirty)
        } else {
            let s = &self.workspace.parked[self.workspace.offset(index)];
            (&s.project, &s.producer, s.dirty)
        }
    }
    /// Stays the same while the tab moves.
    pub(super) fn tab_id(&self, index: usize) -> u64 {
        if index == self.workspace.active {
            self.workspace.id
        } else {
            self.workspace.parked[self.workspace.offset(index)].id
        }
    }
    pub(super) fn thread_owner_mut(&mut self, index: usize) -> &mut Producer {
        let w = &mut self.workspace;
        if index == w.active {
            w.memory.mark();
            &mut self.producer
        } else {
            let i = w.offset(index);
            let s = &mut w.parked[i];
            s.memory.mark();
            &mut s.producer
        }
    }
    pub(crate) fn open_threads(&mut self) {
        self.workspace.browser = true;
        let list = &mut self.workspace.sidebar;
        list.query.clear();
        list.filter = 0;
        list.focus = true;
        self.show_producer = true;
    }
    pub(super) fn mark_threads(&mut self) {
        self.workspace.memory.mark();
    }
    pub(super) fn key_in_use(&self, key: &ProjectKey) -> Option<usize> {
        if self.workspace.memory.key.as_ref() == Some(key) {
            return Some(self.project_index());
        }
        self.workspace
            .parked
            .iter()
            .position(|s| s.memory.key.as_ref() == Some(key))
            .map(|n| n + usize::from(n >= self.project_index()))
    }
    /// Saved threads for the current song are still being read.
    pub(in crate::studio) fn restoring_threads(&self) -> bool {
        self.workspace.memory.loading.is_some()
    }
    pub(super) fn bind_threads(&mut self, key: ProjectKey, load: bool) {
        let w = &mut self.workspace;
        if w.memory.key.as_ref() == Some(&key) {
            return;
        }
        if let Some(index) = w.layouts.iter().position(|(k, _)| k == &key)
            && let Some((_, layout)) = w.layouts.remove(index)
            && load
        {
            self.floating = layout;
            self.floating.refresh(&self.producer);
        }
        w.memory.flush(&w.store, &self.producer);
        w.memory = Memory {
            stamp: None,
            key: Some(key.clone()),
            loading: load.then(|| w.store.load(key)),
            due: None,
        };
        if !load {
            w.memory.mark();
        }
    }
    pub(super) fn open_project(&mut self, p: Project, path: Option<PathBuf>) {
        let path_is_file = path.is_some();
        let key = path.as_deref().map(ProjectKey::local);
        if let Some(i) = key.as_ref().and_then(|key| self.key_in_use(key)) {
            self.switch_project(i);
            return;
        }
        let mut session = Session::new(self.workspace.next_id, p, path, self.producer.fresh());
        self.workspace.next_id += 1;
        let initial = path_is_file
            && self.workspace.id == 0
            && self.workspace.parked.is_empty()
            && !self.dirty
            && !self.history.can_undo()
            && !self.history.can_redo()
            && self.workspace.memory.key.is_none()
            && !self.producer.has_content()
            && !self.playing;
        session.exchange(self);
        if !initial {
            self.workspace.parked.insert(self.workspace.active, session);
            self.workspace.active = self.workspace.parked.len();
        }
        self.workspace.browser = false;
        self.show_track(0);
        if let Some(key) = key {
            self.bind_threads(key, true);
        }
    }
    pub(super) fn switch_project(&mut self, index: usize) {
        self.history.versions.flush();
        if index == self.project_index() || index >= self.project_count() {
            return;
        }
        let mut next = self.workspace.parked.remove(self.workspace.offset(index));
        next.exchange(self);
        self.workspace.parked.insert(
            self.workspace.active - usize::from(index < self.workspace.active),
            next,
        );
        self.workspace.active = index;
        self.repair_selection();
    }
    fn creation_parent(&self) -> Option<usize> {
        let w = &self.workspace;
        let parent = w.created.get(&w.id)?;
        if self.history.can_undo()
            || self.dirty
            || self.path.is_some()
            || self.projects.linked()
            || self.projects.awaiting_link()
            || self.producer.has_content()
            || w.memory.key.is_some()
            || self.file_job.is_some()
            || self.projects.saving()
            || self.recording.open
        {
            return None;
        }
        let i = w.parked.iter().position(|s| s.id == *parent)?;
        Some(i + usize::from(i >= w.active))
    }
    pub(super) fn can_undo(&self) -> bool {
        self.history.can_undo() || self.creation_parent().is_some()
    }
    fn restore_ready(&self) -> bool {
        self.workspace
            .restore
            .last()
            .is_some_and(|(id, _, _)| *id == self.workspace.id)
            && self.file_job.is_none()
            && !self.projects.saving()
            && !self.recording.open
    }
    pub(super) fn can_redo(&self) -> bool {
        self.restore_ready() || self.history.can_redo()
    }
    pub(super) fn clear_tab_redo(&mut self) {
        for (_, _, s) in self.workspace.restore.drain(..) {
            self.workspace.created.remove(&s.id);
        }
    }
    pub(super) fn step_creation(&mut self, redo: bool) -> bool {
        if redo && self.restore_ready() {
            let (_, at, mut next) = self.workspace.restore.pop().unwrap();
            next.exchange(self);
            self.workspace.parked.insert(self.workspace.active, next);
            self.workspace.active = at.min(self.workspace.parked.len());
        } else if !redo && let Some(parent) = self.creation_parent() {
            let at = self.workspace.active;
            let mut prior = self.workspace.parked.remove(self.workspace.offset(parent));
            prior.exchange(self);
            self.workspace.active = parent - usize::from(parent > at);
            self.workspace.restore.push((self.workspace.id, at, prior));
        } else {
            return false;
        }
        self.workspace.browser = false;
        self.repair_selection();
        true
    }
    pub(super) fn close_project(&mut self) {
        if let Some(key) = self.workspace.memory.key.clone() {
            let layouts = &mut self.workspace.layouts;
            layouts.retain(|(k, _)| k != &key);
            layouts.push_front((key, self.floating));
            layouts.truncate(128);
        }
        self.clear_tab_redo();
        self.workspace.created.remove(&self.workspace.id);
        self.workspace
            .memory
            .flush(&self.workspace.store, &self.producer);
        let n = self
            .workspace
            .active
            .min(self.workspace.parked.len().saturating_sub(1));
        let mut next = if self.workspace.parked.is_empty() {
            self.workspace.next_id += 1;
            Session::new(
                self.workspace.next_id - 1,
                Project::default(),
                None,
                self.producer.fresh(),
            )
        } else {
            self.workspace.parked.remove(n)
        };
        next.exchange(self);
        self.workspace.active = n;
        self.workspace.browser = false;
        self.repair_selection();
    }
    pub(super) fn workspace_action(&mut self, a: Action) {
        match a {
            Action::New | Action::Demo | Action::Fork => {
                let mut p = match a {
                    Action::New => Project::default(),
                    Action::Demo => Project::demo(),
                    _ => self.project.clone(),
                };
                let fork = matches!(a, Action::Fork);
                if fork {
                    p.name = format!("{} · Take 2", p.name.chars().take(48).collect::<String>());
                }
                let base = p.name.clone();
                let mut n = 2;
                while (0..self.project_count()).any(|i| self.project_at(i).0.name == p.name) {
                    p.name = format!("{base} {n}");
                    n += 1;
                }
                let parent = self.workspace.id;
                self.clear_tab_redo();
                self.open_project(p, None);
                if matches!(a, Action::New) {
                    self.workspace.created.insert(self.workspace.id, parent);
                }
                if fork {
                    self.dirty = true;
                    self.baseline = None;
                }
            }
            Action::SwitchProject(i) => self.switch_project(i),
            Action::CloseProject => self.close_project(),
            Action::NewThread(i) | Action::Thread(i, _) if i < self.project_count() => {
                self.switch_project(i);
                match a {
                    Action::NewThread(_) => {
                        self.producer.new_chat();
                        self.focus_prompt = true;
                    }
                    Action::Thread(_, id) => self.producer.choose_thread(id),
                    _ => unreachable!(),
                }
                self.workspace.browser = false;
                self.show_producer = true;
                self.mark_threads();
            }
            Action::StopThread(i, id) if i < self.project_count() => {
                if i == self.project_index() {
                    self.producer.stop_thread(id);
                    self.mark_threads();
                } else {
                    let offset = self.workspace.offset(i);
                    let s = &mut self.workspace.parked[offset];
                    s.producer.stop_thread(id);
                    s.memory.mark();
                }
            }
            _ => {}
        }
    }
    pub(super) fn thread_tick(&mut self, ctx: &Context) {
        let focus = self.selection();
        let foreground = self.show_producer && !self.workspace.browser;
        let apply = self.pending.is_none()
            && self.error.is_none()
            && !self.recording.open
            && !self.file_job.as_ref().is_some_and(|j| j.reading)
            && !ctx.input(|i| i.pointer.primary_down());
        let place = self.focused();
        let (changed, update) = self.producer.drive(
            ctx,
            &mut self.project,
            &mut self.history,
            focus,
            foreground,
            apply,
        );
        if update {
            self.mark_threads();
        }
        if changed {
            self.projects.edited();
            self.dirty = self.baseline.as_ref() != Some(&self.project);
            self.refocus(place);
            self.status = self.undo_note("Producer edited the song");
            if let Some(old) = self.producer.take_replaced() {
                self.glow.follow(&old, &self.project);
            }
            self.refresh_playback();
        }
        let edited = self.undo_note("Producer edited the song");
        let w = &mut self.workspace;
        let mut failure = w.store.error();
        if let Err(e) = w.memory.tick(&w.store, &mut self.producer, ctx) {
            failure = Some(e.to_string());
        }
        for s in &mut w.parked {
            let focus = Selection {
                track: s.track,
                clip: s.clip,
                note: s.note,
                picked: s.picked,
            };
            s.history.versions.bind(ctx, s.path.as_deref());
            if let Err(e) = s.history.versions.poll(ctx, false) {
                s.status = format!("History · {e:#}")
            }
            let (changed, update) = s.producer.drive(
                ctx,
                &mut s.project,
                &mut s.history,
                focus,
                false,
                self.pending.is_none(),
            );
            if changed {
                s.dirty = s.baseline.as_ref() != Some(&s.project);
                s.status = edited.clone();
            }
            if update {
                s.memory.mark();
            }
            if let Err(e) = s.memory.tick(&w.store, &mut s.producer, ctx) {
                failure = Some(e.to_string());
            }
        }
        if let Some(msg) = failure {
            self.error = Some(format!("Local Producer history · {msg}"));
        }
        self.settle_wanted_thread();
        let mut called = self.producer.take_call();
        for s in &mut self.workspace.parked {
            called |= s.producer.take_call();
        }
        if called && !ctx.input(|i| i.focused) {
            // Flashes the taskbar button or bounces the dock icon until Vibe is in front.
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                UserAttentionType::Informational,
            ));
        }
    }
    pub(super) fn after_threads(&mut self, ctx: &Context, before: Option<u64>) {
        let w = &mut self.workspace;
        let left = self.producer.take_left();
        if !left.is_empty() {
            for s in &mut w.parked {
                left.iter().for_each(|p| s.producer.drop_account(*p));
                s.memory.mark();
            }
            w.memory.mark();
        }
        if before.is_some_and(|stamp| self.producer.stamp() != stamp) {
            w.memory.mark();
        }
        if w.memory.due.is_some() {
            ctx.request_repaint_after(Duration::from_millis(360));
        }
    }
    pub(super) fn temporary_threads(&self, i: usize) -> bool {
        let memory = if i == self.project_index() {
            &self.workspace.memory
        } else {
            &self.workspace.parked[self.workspace.offset(i)].memory
        };
        memory.key.is_none() && self.project_at(i).1.has_content()
    }
    pub(super) fn closing_work(&self, all: bool) -> bool {
        (0..self.project_count()).any(|i| {
            if !all && i != self.project_index() {
                return false;
            }
            let (_, p, dirty) = self.project_at(i);
            dirty || p.has_work() || self.temporary_threads(i)
        })
    }
    pub(super) fn close_details(&self, all: bool) -> (usize, usize, usize) {
        let mut dirty = 0;
        let mut running = 0;
        let mut temporary = 0;
        for i in 0..self.project_count() {
            if !all && i != self.project_index() {
                continue;
            }
            let (_, p, d) = self.project_at(i);
            dirty += d as usize;
            running += p.all().filter(|a| a.is_running()).count();
            temporary += self.temporary_threads(i) as usize;
        }
        (dirty, running, temporary)
    }
    pub(super) fn prepare_close(&mut self) {
        if self.dirty {
            return;
        }
        let projects = 0..self.project_count();
        if let Some(n) = projects
            .clone()
            .find(|&i| self.project_at(i).2)
            .or_else(|| projects.into_iter().find(|&i| self.temporary_threads(i)))
        {
            self.switch_project(n);
        }
    }
    pub(super) fn flush_threads(&mut self) {
        let w = &mut self.workspace;
        w.memory.flush(&w.store, &self.producer);
        for s in &mut w.parked {
            s.memory.flush(&w.store, &s.producer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;
    fn studio(ctx: &Context) -> Studio {
        Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()))
    }
    fn step(s: &mut Studio, ctx: &Context, mods: Modifiers, key: Option<Key>) {
        let mut frame = eframe::Frame::_new_kittest();
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
            modifiers: mods,
            ..Default::default()
        };
        if let Some(key) = key {
            for pressed in [true, false] {
                input.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: mods,
                });
            }
        }
        let _ = ctx.run(input, |ctx| s.update(ctx, &mut frame));
    }
    #[test]
    fn undo_and_redo_project_creation_from_middle_tab() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.workspace_action(Action::New);
        s.switch_project(0);
        let id = s.workspace.id;
        s.workspace_action(Action::New);
        let new = s.workspace.id;
        s.perform(Action::Undo).unwrap();
        assert_eq!((s.workspace.id, s.project_count()), (id, 2));
        s.perform(Action::Redo).unwrap();
        assert_eq!((s.workspace.id, s.project_index()), (new, 2));
        s.producer.example_busy();
        assert!(!s.can_undo());
    }
    #[test]
    fn panel_defaults_apply_only_to_new_tabs_and_track_panels_follow_reorders() {
        let mut s = studio(&Context::default());
        let before = s.floating.auto_flags();
        s.floating.master.auto = true;
        s.sync_panel_defaults(before);
        s.floating.effects.bind(&mut s.project.tracks[0]);
        s.project.tracks.swap(0, 1);
        assert_eq!(s.floating.effects.track(&s.project), Some(1));
        s.workspace_action(Action::New);
        assert!(s.floating.master.open && s.floating.master.pinned);
        assert!(!s.floating.effects.open);
        s.switch_project(0);
        assert!(s.floating.master.auto && !s.floating.master.open);
        assert_eq!(s.floating.effects.track(&s.project), Some(1));
    }
    #[test]
    fn tabs_keep_order_editor_and_dirty_state_through_every_switch() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.select(2, Some(0));
        s.zoom = 2.;
        s.beat = 13.;
        s.dock = Dock::Cues;
        s.history.record(s.project.clone(), s.selection(), false);
        s.project.name = "Unsaved original".into();
        s.changed();
        s.producer.example_busy();
        let id = s.producer.id();
        for _ in 0..3 {
            s.workspace_action(Action::New);
        }
        let names = ["Unsaved original", "Untitled", "Untitled 2", "Untitled 3"];
        for n in [2, 0, 1, 3, 0, 3, 2, 1, 0] {
            s.switch_project(n);
            assert_eq!(s.project_index(), n);
            for (i, name) in names.iter().enumerate() {
                assert_eq!(s.project_at(i).0.name, *name);
            }
        }
        assert_eq!(s.track, 2);
        assert!(s.dirty && s.history.can_undo() && s.dock == Dock::Cues);
        assert_eq!((s.zoom, s.beat), (2., 13.));
        assert_eq!(s.producer.id(), id);
        assert!(s.producer.is_running());
        s.switch_project(2);
        s.close_project();
        assert_eq!(s.project.name, "Untitled 3");
        assert!(s.closing_work(true) && !s.closing_work(false));
        s.prepare_close();
        assert_eq!(s.project.name, "Unsaved original");
        assert!(s.dirty && s.producer.is_running());
    }
    #[test]
    fn keyboard_new_fork_switch_and_close_do_not_lose_work() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        step(&mut s, &ctx, Modifiers::NONE, None);
        step(
            &mut s,
            &ctx,
            Modifiers::COMMAND | Modifiers::SHIFT,
            Some(Key::N),
        );
        assert_eq!(s.project_count(), 2);
        assert!(s.dirty && s.path.is_none() && s.project.name.contains("Take 2"));
        let old = s.project.tracks[0].clips[0].notes[0].pitch;
        s.project.tracks[0].clips[0].notes[0].pitch = old + 1;
        let (key, held) = shortcuts::Command::Next.default_keys();
        step(&mut s, &ctx, held, Some(key));
        assert_eq!(s.project_index(), 0);
        assert_eq!(s.project.tracks[0].clips[0].notes[0].pitch, old);
        step(&mut s, &ctx, Modifiers::COMMAND, Some(Key::W));
        assert_eq!(s.project_count(), 1);
        assert!(s.dirty);
        step(&mut s, &ctx, Modifiers::COMMAND, Some(Key::W));
        assert!(matches!(s.pending, Some(Action::CloseProject)));
        step(&mut s, &ctx, Modifiers::NONE, Some(Key::Escape));
        assert!(s.dirty && s.pending.is_none() && !s.closing);
    }
    #[test]
    fn completed_thread_on_untitled_song_needs_save_even_without_song_edits() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.producer.example_title("Alternate bridge");
        assert!(!s.dirty && !s.producer.has_drafts() && !s.producer.has_work());
        assert!(s.closing_work(false));
        s.workspace_action(Action::New);
        assert!(!s.closing_work(false) && s.closing_work(true));
        s.prepare_close();
        assert_eq!(s.project_index(), 0);
        assert_eq!(s.close_details(true), (0, 0, 1));
        s.workspace.memory.key = Some(ProjectKey::local(std::path::Path::new("test.vibe")));
        assert!(!s.closing_work(true));
    }
    #[test]
    fn restart_recovers_only_the_matching_saved_projects_threads() -> Result<()> {
        let ctx = Context::default();
        let dir = tempfile::tempdir()?;
        let first = dir.path().join("a.vibe");
        let second = dir.path().join("b.vibe");
        let folder = dir.path().join("threads");
        {
            let mut s = studio(&ctx);
            s.workspace.store = Store::open(Some(folder.clone()));
            s.producer.example();
            s.bind_threads(ProjectKey::local(&first), false);
            s.workspace_action(Action::New);
            s.producer.example_auto();
            s.bind_threads(ProjectKey::local(&second), false);
            s.flush_threads();
        }
        let mut s = studio(&ctx);
        s.workspace.store = Store::open(Some(folder));
        for (path, title) in [
            (&second, "Open up the chorus"),
            (&first, "Widen the chorus"),
        ] {
            s.open_project(Project::default(), Some(path.clone()));
            for _ in 0..200 {
                s.thread_tick(&ctx);
                if s.workspace.memory.loading.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(s.error.is_none());
            assert_eq!(s.producer.caption(), title);
            assert!(!s.producer.is_running());
        }
        assert_eq!(s.project_count(), 2);
        Ok(())
    }
}

mod context;
pub(super) mod labels;
