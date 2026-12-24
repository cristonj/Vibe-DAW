use super::*;

impl Projects {
    pub(super) fn start(&mut self) -> Result<()> {
        let link = Link::start()?;
        webbrowser::open(&link.url)
            .map_err(|_| anyhow::anyhow!("Could not open your default browser."))?;
        self.link = Some(link);
        self.notice.clear();
        Ok(())
    }
    pub(super) fn send(&mut self, command: Value, task: Request) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current request.");
        self.link
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Reconnect in Projects."))?
            .send(command)?;
        self.request = Some(task);
        self.notice.clear();
        Ok(())
    }
    pub(in crate::studio) fn open_cloud(&mut self) -> Result<()> {
        self.open = true;
        if !self.busy() && self.source != Source::Cloud {
            self.list(Source::Cloud)?;
        }
        Ok(())
    }
    pub(super) fn list(&mut self, source: Source) -> Result<()> {
        self.source = source;
        self.query.clear();
        self.notice.clear();
        self.items.clear();
        if !(self.direct() && source == Source::Browser)
            && source != Source::Recent
            && !self.account.is_empty()
            && (source != Source::Cloud || !self.local_only)
        {
            let command = if source == Source::Browser {
                "local"
            } else {
                "list"
            };
            self.send(json!({"type": command}), Request::List)?;
        }
        Ok(())
    }
    pub(super) fn disconnected(&mut self) {
        self.auto_at = None;
        self.auto_saving = false;
        self.auto_wait = None;
        self.link = None;
        self.pc = Default::default();
        self.account.clear();
        self.items.clear();
        self.query.clear();
        self.notice.clear();
        if matches!(self.request, Some(Request::End)) {
            self.unlink();
        } else if let Some(song) = self.linked.take() {
            self.detached = Some((std::mem::take(&mut self.uid), song));
        }
        self.uid.clear();
        self.local_only = false;
        self.decode = None;
        self.request = None;
        self.ready = None;
    }
}
impl Studio {
    pub(in crate::studio) fn stop_waiting(&mut self) {
        let saving = self.projects.saving();
        if saving {
            self.projects.pause_autosave();
        }
        self.projects.disconnected();
        self.projects.restore_link();
        self.clear_status();
        if saving {
            self.error = Some(
                "Stopped waiting for project sync. The upload may still finish. \
                 Check the shared copy before retrying. Your current song is still here."
                    .into(),
            );
        }
    }
    // No cloud operation is triggered by opening a local file. Saving a new
    // cloud copy explicitly selects it as the current Ctrl+S destination.
    pub(in crate::studio) fn save_cloud(&mut self, copy: bool, then: Option<Action>) {
        let state = &mut self.projects;
        let result = (|| -> Result<()> {
            ensure!(
                !state.busy() && !state.local_only && !state.account.is_empty(),
                "Wait for the connection to finish."
            );
            let target = if copy { None } else { state.linked.clone() };
            // Compare the acknowledgment with exactly what was in the editor.
            // Compact only the outgoing copy or unused audio can make a clean
            // project look dirty forever and repeatedly save on a tab switch.
            let snapshot = self.project.clone();
            let mut work = snapshot.clone();
            files::compact(&mut work);
            if copy
                && (state.linked() || state.items.iter().any(|s| !s.legacy && s.name == work.name))
            {
                work.name = state.copy_name(&work.name);
            }
            state
                .link
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Reconnect in Projects."))?
                .send_with(move || {
                    files::optimize_samples(&mut work);
                    let mut request = json!({
                        "type": "save",
                        "id": target.as_ref().map(|s| &s.id),
                        "revision": target.as_ref().map(|s| &s.revision)
                    });
                    request["file"] = files::cloud_file(&work)?;
                    Ok(request)
                })?;
            state.request = Some(Request::Save(Box::new(snapshot), then));
            state.notice.clear();
            self.pending = None;
            self.status = "Syncing project…".into();
            Ok(())
        })();
        if let Err(e) = result {
            if self.projects.auto_saving {
                self.projects.pause_autosave();
                self.projects.notice = e.to_string();
                self.status = "Sync paused · See Projects".into();
                return;
            }
            self.error = Some(e.to_string());
        }
    }

    pub(in crate::studio) fn open_received(&mut self) -> Result<()> {
        let (song, project) = self
            .projects
            .ready
            .take()
            .ok_or_else(|| anyhow::anyhow!("Reconnect to open this project."))?;
        let key = thread_store::Key::cloud(&self.projects.uid, &song.id);
        if !song.legacy
            && let Some(index) = self.key_in_use(&key)
        {
            self.switch_project(index);
            self.workspace.browser = false;
            return Ok(());
        }
        self.open_project(project, None);
        if song.legacy {
            self.legacy_notice();
        } else {
            self.bind_threads(key, true);
            self.projects.linked = Some(song);
            self.status = "Linked project · Automatic sync".into();
        }
        Ok(())
    }

    pub(super) fn received(&mut self, mut event: Value) -> Result<()> {
        let state = &mut self.projects;
        match event["type"].as_str() {
            Some("linkFailed") => {
                let reason = event["message"]
                    .as_str()
                    .unwrap_or("Connection failed")
                    .to_string();
                state.disconnected();
                state.link_problem = Link::pc_saved();
                state.notice = reason;
            }
            Some("paired") => {
                state.pc.invite = None;
                state.pc.count = event["count"].as_u64().unwrap_or_default();
                state.notice = "Device paired. It can now open and edit your projects.".into();
            }
            Some("changed") if state.pc.host => {
                let path: PathBuf = serde_json::from_value(event["path"].take())?;
                self.reload_own(path);
            }
            Some("hello") => {
                state.pc.host = event["host"] == true;
                state.pc.count = event["count"].as_u64().unwrap_or_default();
                state.pc.join.clear();
                state.account = event["account"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(120)
                    .collect();
                ensure!(!state.account.is_empty(), "No account selected.");
                state.local_only = event["localOnly"] == true;
                state.resume(event["uid"].as_str().unwrap_or_default());
                if state.link.as_ref().is_some_and(|l| l.restoring)
                    && (!state.open || state.source == Source::Recent)
                {
                    return Ok(());
                }
                if state.pc.host && state.link.as_ref().is_some_and(|l| !l.restoring) {
                    state.open = true;
                    return state.send(json!({"type":"invite"}), Request::Invite);
                }
                let source = if state.local_only || state.source == Source::Browser {
                    Source::Browser
                } else {
                    Source::Cloud
                };
                state.open = true;
                state.list(source)?;
            }
            Some("bye") => {
                let saving = state.saving();
                state.disconnected();
                if saving {
                    bail!("Disconnected during save. Check your cloud copy before retrying.")
                }
                self.status = "Project connection closed".into();
            }
            Some("error") => bail!(
                "{}",
                event["message"]
                    .as_str()
                    .unwrap_or("Cloud project request failed.")
                    .chars()
                    .take(256)
                    .collect::<String>()
            ),
            Some("result") => match state.request.take() {
                Some(Request::Invite) => {
                    state.pc.invite = event["code"]
                        .as_str()
                        .map(|code| (code.into(), Instant::now()));
                }
                Some(Request::List) => {
                    let mut entries: Vec<Song> = serde_json::from_value(event["items"].take())?;
                    ensure!(entries.len() <= 1000, "Project list too large.");
                    for song in &mut entries {
                        song.check()?;
                        // Another computer never picks a file on this one.
                        song.path.take_if(|_| !state.pc.host);
                    }
                    state.items = entries;
                }
                Some(Request::Open(song)) => {
                    let file = event["file"].take();
                    let (send, recv) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = send.send(files::from_cloud(file));
                    });
                    state.decode = Some((song, recv));
                }
                Some(Request::Save(mut snapshot, then)) => {
                    let song: Song = serde_json::from_value(event["item"].take())?;
                    song.check()?;
                    ensure!(!song.legacy, "Web projects cannot be overwritten.");
                    if state.auto_saving {
                        ensure!(
                            state.linked.as_ref().is_some_and(|prev| prev.id == song.id),
                            "The cloud save destination changed."
                        );
                    }
                    state.auto_saving = false;
                    state.auto_wait = None;
                    state.auto_at = None;
                    state.paused.remove(&(state.uid.clone(), song.id.clone()));
                    if state.source == Source::Cloud {
                        state.items.retain(|s| s.id != song.id);
                        state.items.insert(0, song.clone());
                    }
                    // A download of this very song predates the successful save.
                    // Reopening it would lose the visible edit and its new revision.
                    let saved_target = matches!(then, Some(Action::OpenCloud))
                        && state
                            .ready
                            .as_ref()
                            .is_some_and(|(pending, _)| !pending.legacy && pending.id == song.id);
                    if saved_target {
                        state.cancel_open();
                    }
                    self.history.rename_copy(&snapshot.name, &song.name);
                    if self.project.name == snapshot.name {
                        self.project.name.clone_from(&song.name);
                    }
                    snapshot.name.clone_from(&song.name);
                    let key = thread_store::Key::cloud(&state.uid, &song.id);
                    state.linked = Some(song);
                    self.history.versions.cloud_saved(&snapshot);
                    self.baseline = Some(*snapshot);
                    self.path = None;
                    self.dirty = self.baseline.as_ref() != Some(&self.project);
                    self.status = "Project synced".into();
                    state.notice = if self.dirty {
                        "Saved the earlier edit. New changes are unsaved."
                    } else {
                        "Saved. Edits now sync automatically."
                    }
                    .into();
                    self.bind_threads(key, false);
                    if !saved_target && let Some(next) = then {
                        self.queue(next);
                    }
                }
                _ => bail!("Unexpected cloud response."),
            },
            _ => bail!("Invalid project connection."),
        }
        Ok(())
    }
    fn phone(&mut self, remote: super::super::link::Remote) -> Result<Value> {
        let cmd = &remote.command;
        let id = cmd["id"].as_str().unwrap_or_default();
        (remote.allowed)()?;
        ensure!(
            self.projects.uid.starts_with("pc-"),
            "Connect is starting. Retry shortly."
        );
        let own = remote.path.clone();
        let key = own.as_deref().map_or_else(
            || thread_store::Key::cloud(&self.projects.uid, id),
            thread_store::Key::local,
        );
        let previous = self.project_index();
        if cmd["type"] == "song.delete" {
            if let Some(index) = self.key_in_use(&key) {
                self.close_for_phone(index)?;
            }
            let (head, _) = (remote.load)()?;
            self.projects.items.retain(|s| s.id != id);
            return Ok(json!({"type":"result","song":head}));
        }
        if cmd["type"] == "song.edit" {
            let open = self.key_in_use(&key);
            if let Some(index) = open {
                if index == previous && self.restoring_threads() {
                    bail!(super::super::link::OPENING);
                }
                ensure!(
                    !self.recording.open
                        && self.file_job.is_none()
                        && !self.projects.busy()
                        && self.pending.is_none()
                        && !self.restoring_threads(),
                    "Studio busy. Try again shortly."
                );
                self.switch_project(index);
            }
            // For edits the host callback verifies the revision and commits under
            // the same lock as regular Connect saves. Never open a closed song.
            let result = (|| {
                if open.is_some() {
                    if own.is_some() && self.autosaving() && (self.dirty || self.autosave_busy()) {
                        // The save finishes in a moment.
                        bail!(super::super::link::OPENING);
                    }
                    let current = if let Some(path) = &own {
                        self.disk_stamp() == stamp(path)
                    } else {
                        let linked = self.projects.linked.as_ref();
                        !self.projects.saving()
                            && linked.is_some_and(|s| s.id == id && cmd["revision"] == s.revision)
                    };
                    ensure!(
                        !self.dirty && self.baseline.as_ref() == Some(&self.project) && current,
                        "Save or reopen this song on the computer before editing."
                    );
                }
                let (head, project) = (remote.load)()?;
                let mut song: Song = serde_json::from_value(head.clone())?;
                song.path.clone_from(&own);
                // The worker builds the full arrangement from the committed project.
                let response = json!({"type":"result","song":head});
                if open.is_some() {
                    let changed = self.project != project;
                    if changed {
                        self.take_edit(project);
                    }
                    if let Some(path) = &own {
                        self.note_disk_stamp(stamp(path));
                        if changed {
                            self.history.versions.saved(path, &self.project);
                        }
                    } else {
                        if changed {
                            self.history.versions.cloud_saved(&self.project);
                        }
                        self.projects.linked = Some(song.clone());
                    }
                }
                self.projects.items.retain(|s| s.id != id);
                self.projects.items.insert(0, song);
                Ok(response)
            })();
            if self.project_index() != previous {
                self.switch_project(previous);
            }
            return result;
        }
        let index = if let Some(i) = self.key_in_use(&key) {
            i
        } else {
            ensure!(
                !self.recording.open
                    && self.file_job.is_none()
                    && !self.projects.saving()
                    && self.pending.is_none(),
                "Studio busy. Try again shortly."
            );
            ensure!(remote.ready, super::super::link::DECODE);
            let seen = own.as_deref().and_then(stamp);
            let (head, p) = (remote.load)()?;
            ensure!(Instant::now() < remote.expires, "Request expired");
            let song: Song = serde_json::from_value(head)?;
            song.check()?;
            let local = own.is_some();
            self.open_project(p, own);
            if local {
                self.note_disk_stamp(seen);
            } else {
                self.bind_threads(key, true);
                self.projects.linked = Some(song);
            }
            self.project_index()
        };
        // Stay on a newly opened song until its saved threads are restored.
        if index == self.project_index() && self.restoring_threads() {
            bail!(super::super::link::OPENING);
        }
        if matches!(
            cmd["type"].as_str(),
            Some("producer.thread" | "producer.threads" | "producer.options")
        ) {
            if cmd["type"] == "producer.threads" {
                self.thread_owner_mut(index).assign_phone_ids();
            }
            let (project, producer, _) = self.project_at(index);
            let result = producer.phone_read(cmd, project);
            if previous != self.project_index() {
                self.switch_project(previous);
            }
            return result;
        }
        if index != self.project_index() {
            ensure!(
                !self.recording.open
                    && self.file_job.is_none()
                    && !self.projects.saving()
                    && self.pending.is_none(),
                "Studio busy. Try again shortly."
            );
            self.switch_project(index);
        }
        let result = self.phone_write(cmd, remote.recording);
        self.mark_threads();
        result
    }

    /// Closes a tab whose song is about to go. Nothing unsaved is ever lost.
    fn close_for_phone(&mut self, index: usize) -> Result<()> {
        ensure!(
            !self.recording.open
                && self.file_job.is_none()
                && !self.projects.busy()
                && self.pending.is_none()
                && !self.restoring_threads(),
            "Studio busy. Try again shortly."
        );
        let previous = self.project_index();
        let (_, producer, dirty) = self.project_at(index);
        let working = producer.all().any(|a| a.is_running());
        ensure!(
            !dirty && !working && !self.temporary_threads(index),
            "This song is open on the computer with unsaved work. Save or close it there first."
        );
        ensure!(
            index != previous || !self.playing,
            "This song is playing on the computer. Stop it there first."
        );
        self.switch_project(index);
        self.close_project();
        if previous != index {
            self.switch_project(previous - usize::from(previous > index));
        }
        Ok(())
    }

    /// Another device's edit becomes the open song. Undo brings back the old one.
    fn take_edit(&mut self, project: Project) {
        self.history.versions.edit(&self.project, &project, None);
        self.history
            .record(self.project.clone(), self.editor_selection(), false);
        self.project = project;
        self.baseline = Some(self.project.clone());
        self.changed();
    }
    fn reload_own(&mut self, path: PathBuf) {
        let key = thread_store::Key::local(&path);
        if self.key_in_use(&key).is_none() {
            return;
        }
        let (send, song) = mpsc::channel();
        let file = path.clone();
        std::thread::spawn(move || {
            let _ = send.send((|| {
                let seen = stamp(&file).context("The file is gone")?;
                let project = files::load(&file)?.0;
                ensure!(stamp(&file) == Some(seen.clone()), "The file changed again");
                Ok((seen, project))
            })());
        });
        self.projects.reload = Some(Reload { path, song });
    }
    /// Shows what another device saved, unless this one has newer edits. Then
    /// the automatic save keeps both.
    fn finish_reload(&mut self) {
        if self.autosave_busy() || self.file_job.is_some() || self.recording.open {
            return;
        }
        let Some(reload) = &self.projects.reload else {
            return;
        };
        let loaded = match reload.song.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            loaded => loaded,
        };
        let path = self.projects.reload.take().unwrap().path;
        let (Ok(Ok((seen, project))), Some(index)) =
            (loaded, self.key_in_use(&thread_store::Key::local(&path)))
        else {
            return;
        };
        let previous = self.project_index();
        self.switch_project(index);
        if !self.dirty && self.disk_stamp() != Some(seen.clone()) {
            if self.project != project {
                self.take_edit(project);
                self.history.versions.saved(&path, &self.project);
            }
            self.note_disk_stamp(Some(seen));
        }
        self.switch_project(previous);
    }

    pub(in crate::studio) fn poll_projects(&mut self, ctx: &Context) {
        self.finish_reload();
        while let Some(remote) = self
            .projects
            .link
            .as_ref()
            .and_then(|l| l.remote.try_recv().ok())
        {
            if Instant::now() < remote.expires {
                let reply = remote.reply.clone();
                let _ = reply.send(self.phone(remote));
            }
        }
        if let Some(retry) = self.projects.retry_link {
            if retry <= Instant::now() {
                self.projects.restore_link();
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let Some(link) = &self.projects.link else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(if self.projects.busy() {
            45
        } else {
            400
        }));
        let automatic = self.projects.auto_saving;
        let saving = self.projects.saving();
        let deferred = match &self.projects.request {
            Some(Request::Save(_, then)) if automatic => *then,
            _ => None,
        };
        let result = match link.try_recv() {
            Ok(event) => self.received(event),
            Err(mpsc::TryRecvError::Disconnected) => {
                if saving {
                    self.projects.pause_autosave();
                }
                self.projects.disconnected();
                self.projects.restore_link();
                if saving {
                    Err(anyhow::anyhow!(
                        "Disconnected during save. Check the destination before retrying."
                    ))
                } else {
                    self.status = "Sync disconnected · Reconnect in Projects".into();
                    Ok(())
                }
            }
            Err(mpsc::TryRecvError::Empty)
                if !link.desktop
                    && self
                        .projects
                        .auto_wait
                        .is_some_and(|start| start.elapsed() >= SAVE_WAIT) =>
            {
                // A missing browser must not trap a user in the current tab.
                // The remote write may have happened. Leave this binding paused
                // until the user verifies the revision in Projects.
                self.projects.pause_autosave();
                self.projects.disconnected();
                self.projects.restore_link();
                Err(anyhow::anyhow!(
                    "The browser has not confirmed this save. Check the cloud copy."
                ))
            }
            Err(mpsc::TryRecvError::Empty) => self.finish_download(),
        };
        if let Err(e) = result {
            if saving {
                self.projects.pause_autosave();
            }
            self.projects.request = None;
            self.projects.decode = None;
            if automatic {
                self.projects.notice = format!("Sync paused. {e}");
                self.status = "Sync paused · See Projects".into();
                if let Some(action) = deferred
                    && !matches!(action, Action::Save | Action::OpenCloud)
                {
                    self.queue(action);
                }
            } else {
                self.projects.notice.clear();
                self.clear_status();
                self.error = Some(format!("Projects · {e}"));
            }
        } else {
            self.autosave_cloud(ctx);
        }
    }
    pub(super) fn finish_download(&mut self) -> Result<()> {
        let Some((_, rx)) = &self.projects.decode else {
            return Ok(());
        };
        let file = match rx.try_recv() {
            Ok(file) => file?,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => bail!("Project import could not finish."),
        };
        ensure!(
            self.file_job.is_none()
                && self.pending.is_none()
                && self.action.is_none()
                && self.error.is_none(),
            "Finish the current operation and try again."
        );
        let (song, _) = self.projects.decode.take().unwrap();
        ensure!(song.legacy == file.1, "Unexpected project format.");
        self.projects.ready = Some((song, file.0));
        self.projects.open = false;
        self.queue(Action::OpenCloud);
        Ok(())
    }
}

#[test]
fn phone_edits_protect_dirty_tabs_and_allow_undo() -> Result<()> {
    use super::super::link::Remote;
    use std::sync::mpsc::sync_channel;
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(Context::default()));
    let original = Project::default();
    s.reset(original.clone(), None);
    s.projects.uid = "pc-test".into();
    s.bind_threads(thread_store::Key::cloud(&s.projects.uid, "id"), false);
    let head = json!({"id":"id","name":"Untitled","bpm":100,"revision":"a","legacy":false});
    s.projects.linked = Some(serde_json::from_value(head.clone())?);
    let request = || {
        let mut next = head.clone();
        next["revision"] = json!("b");
        let mut p = original.clone();
        p.bpm = 120.;
        Remote {
            recording: None,
            command: json!({"type":"song.edit","id":"id","revision":"a"}),
            reply: sync_channel(1).0,
            expires: Instant::now() + Duration::from_secs(10),
            path: None,
            ready: true,
            allowed: Box::new(|| Ok(())),
            load: Box::new(move || Ok((next.clone(), p.clone()))),
        }
    };
    s.dirty = true;
    assert!(s.phone(request()).is_err());
    assert_eq!(s.project.bpm, 100.);
    s.dirty = false;
    assert_eq!(s.phone(request())?["song"]["revision"], "b");
    assert!(!s.dirty);
    assert_eq!(s.project.bpm, 120.);
    assert!(s.phone(request()).is_err());
    s.perform(Action::Undo)?;
    assert_eq!(s.project.bpm, 100.);
    assert!(s.dirty);
    Ok(())
}

#[test]
fn devices_edit_this_computers_own_projects_in_place() -> Result<()> {
    use super::super::link::{DECODE, OPENING, Remote};
    use std::sync::mpsc::sync_channel;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("Mine.vibe");
    let original = Project::default();
    files::save(&original, &path)?;
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(Context::default()));
    s.projects.uid = "pc-test".into();
    let head = json!({"id":"id","name":"Untitled","bpm":100,"revision":"a","legacy":false});
    let request = |kind: &str, ready: bool, bpm: f32| {
        let (head, file) = (head.clone(), path.clone());
        let edit = kind == "song.edit";
        Remote {
            recording: None,
            command: json!({"type":kind,"id":"id","revision":"a"}),
            reply: sync_channel(1).0,
            expires: Instant::now() + Duration::from_secs(10),
            path: Some(path.clone()),
            ready,
            allowed: Box::new(|| Ok(())),
            load: Box::new(move || {
                let mut p = files::load(&file)?.0;
                if edit {
                    p.bpm = bpm;
                    files::save(&p, &file)?;
                }
                Ok((head.clone(), p))
            }),
        }
    };
    // A closed song decodes elsewhere first, then opens as the file it is.
    let error = s.phone(request("producer.threads", false, 0.)).unwrap_err();
    assert_eq!(error.to_string(), DECODE);
    let error = s.phone(request("producer.threads", true, 0.)).unwrap_err();
    assert_eq!(error.to_string(), OPENING);
    let ctx = Context::default();
    for _ in 0..500 {
        s.thread_tick(&ctx);
        if !s.restoring_threads() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(s.path.as_ref(), Some(&path));
    assert!(!s.projects.linked() && !s.dirty);
    let tabs = s.project_count();

    s.phone(request("song.edit", true, 121.))?;
    assert_eq!((s.project.bpm, s.project_count()), (121., tabs));
    assert!(!s.dirty && s.disk_stamp() == stamp(&path));
    s.phone(request("song.edit", true, 122.))?;
    s.perform(Action::Undo)?;
    assert_eq!(s.project.bpm, 121.);
    assert!(s.phone(request("song.edit", true, 123.)).is_err());
    s.perform(Action::Redo)?;
    s.dirty = false;

    // Another computer saved over the file. The open song follows.
    let mut next = original;
    next.bpm = 140.;
    files::save(&next, &path)?;
    // Force the timestamp collision observed on Linux ARM64. Atomic replacement
    // must still be visible to both reload and conflict detection.
    #[cfg(unix)]
    std::fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(s.disk_stamp().unwrap().modified)?;
    let event = json!({"type":"changed","path":path});
    s.projects.pc.host = true;
    s.received(event.clone())?;
    let settle = |s: &mut Studio| {
        for _ in 0..500 {
            s.finish_reload();
            if s.projects.reload.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Still loading");
    };
    settle(&mut s);
    assert_eq!(s.project.bpm, 140.);
    assert!(!s.dirty && s.disk_stamp() == stamp(&path));
    // Newer edits here stay.
    s.project.bpm = 77.;
    s.changed();
    next.bpm = 150.;
    files::save(&next, &path)?;
    s.received(event)?;
    settle(&mut s);
    assert_eq!(s.project.bpm, 77.);
    assert!(s.disk_stamp() != stamp(&path));
    Ok(())
}
