use super::*;
fn studio() -> Studio {
    Studio::new(&eframe::CreationContext::_new_kittest(Context::default()))
}

fn client() -> Result<Studio> {
    let mut s = studio();
    let link = Link::start()?;
    let hello = json!({"type":"hello","account":"Test","uid":"synthetic-a"});
    assert_eq!(link.test_post(hello)["type"], "ready");
    s.projects.link = Some(link);
    s.poll_projects(&Context::default());
    let link = s.projects.link.as_ref().unwrap();
    assert_eq!(link.test_post(json!({"type":"poll"}))["type"], "list");
    assert_eq!(
        link.test_post(json!({"type":"result","items":[record()]}))["type"],
        "ok"
    );
    s.poll_projects(&Context::default());
    s.projects.linked = Some(s.projects.items[0].clone());
    Ok(s)
}
#[test]
fn opening_current_song_then_saving_keeps_the_edit_and_next_revision() -> Result<()> {
    let mut s = client()?;
    s.projects.ready = Some((s.projects.linked.clone().unwrap(), s.project.clone()));
    let old = s.project.tracks[0].clips[0].notes[0].pitch;
    s.project.tracks[0].clips[0].notes[0].pitch = old + 1;
    s.dirty = true;
    s.save(false, Some(Action::OpenCloud));
    let link = s.projects.link.as_ref().unwrap();
    let request = link.test_post(json!({"type":"poll"}));
    assert_eq!(request["revision"], "abc");
    let mut updated = record();
    updated["revision"] = json!("changed");
    link.test_post(json!({"type":"result","item":updated}));
    s.poll_projects(&Context::default());
    assert!(s.action.is_none() && s.projects.ready.is_none() && !s.dirty);
    assert_eq!(s.project.tracks[0].clips[0].notes[0].pitch, old + 1);
    s.save(false, None);
    let link = s.projects.link.as_ref().unwrap();
    let second = link.test_post(json!({"type":"poll"}));
    assert_eq!(second["revision"], "changed");
    assert_eq!(request["file"], second["file"]);
    updated["revision"] = json!("third");
    link.test_post(json!({"type":"result","item":updated}));
    s.poll_projects(&Context::default());
    assert_eq!(s.projects.linked.as_ref().unwrap().revision, "third");
    Ok(())
}
#[test]
fn stalled_cloud_save_can_be_abandoned_and_the_song_saved_locally() -> Result<()> {
    let mut s = client()?;
    s.projects.list(Source::Recent)?;
    s.project.name = "Keep all edits".into();
    s.dirty = true;
    s.save(false, Some(Action::Close));
    let request = s
        .projects
        .link
        .as_ref()
        .unwrap()
        .test_post(json!({"type":"poll"}));
    assert_eq!(request["type"], "save");
    // No reply. The user closed the browser while it was uploading.
    assert!(s.projects.saving());
    s.projects.show_pending_save();
    let ctx = Context::default();
    theme(&ctx);
    for _ in 0..3 {
        let _ = ctx.run(RawInput::default(), |c| s.project_window(c));
    }
    s.last_status.clone_from(&s.status);
    s.status_until = None;
    let frame = ctx.run(RawInput::default(), |c| {
        if s.show_footer(c) {
            TopBottomPanel::bottom("footer")
                .exact_height(31.)
                .show(c, |ui| s.footer(ui));
        }
        s.project_window(c);
    });
    assert!(s.projects.source == Source::Recent);
    for action in ["Stop waiting", "Save as…", "Saving to cloud…"] {
        assert!(
            frame
                .shapes
                .iter()
                .any(|shape| matches!(&shape.shape, Shape::Text(t) if t.galley.text()==action)),
            "Missing {action}"
        );
    }
    s.stop_waiting();
    assert!(s.dirty && !s.closing && s.action.is_none() && !s.projects.saving());
    assert!(s.projects.link.is_none() && !s.projects.linked());
    assert!(s.error.as_ref().unwrap().contains("may still"));
    let dir = tempfile::tempdir()?;
    let local = dir.path().join("rescue.vibe");
    files::save(&s.project, &local)?;
    assert!(files::load(&local)?.0 == s.project);
    Ok(())
}
#[test]
fn pending_save_keeps_browser_rows_with_their_source() -> Result<()> {
    let mut s = client()?;
    s.projects.list(Source::Browser)?;
    let link = s.projects.link.as_ref().unwrap();
    assert_eq!(link.test_post(json!({"type":"poll"}))["type"], "local");
    let mut a = record();
    a["id"] = json!("browser-a");
    a["legacy"] = json!(true);
    let mut b = a.clone();
    b["id"] = json!("browser-b");
    link.test_post(json!({"type":"result","items":[a,b]}));
    s.poll_projects(&Context::default());
    s.projects.open = false;
    s.save(false, None);
    let link = s.projects.link.as_ref().unwrap();
    let saving = link.test_post(json!({"type":"poll"}));
    assert_eq!(saving["id"], "desktop-song");
    s.projects.show_pending_save();
    assert!(s.projects.source == Source::Browser && s.projects.open);
    let mut updated = record();
    updated["revision"] = json!("next");
    s.projects
        .link
        .as_ref()
        .unwrap()
        .test_post(json!({"type":"result","item":updated}));
    s.poll_projects(&Context::default());
    let list = &s.projects;
    assert!(list.source == Source::Browser);
    assert_eq!(list.linked.as_ref().unwrap().revision, "next");
    assert_eq!(
        list.items.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["browser-a", "browser-b"]
    );
    Ok(())
}
#[test]
fn musical_undo_on_a_cloud_copy_preserves_the_new_name_and_id() -> Result<()> {
    let mut s = client()?;
    let original = s.project.clone();
    s.history.record(original.clone(), s.selection(), false);
    s.project.tracks[0].clips[0].notes[0].pitch += 1;
    s.dirty = true;
    s.save_cloud(true, None);
    let link = s.projects.link.as_ref().unwrap();
    let command = link.test_post(json!({"type":"poll"}));
    let mut copy = record();
    copy["id"] = json!("desktop-other");
    copy["name"] = command["file"]["project"]["name"].clone();
    assert_ne!(copy["name"], original.name);
    link.test_post(json!({"type":"result","item":copy}));
    s.poll_projects(&Context::default());
    s.perform(Action::Undo)?;
    assert!(s.project.tracks == original.tracks);
    assert_eq!(s.project.name, copy["name"]);
    s.perform(Action::Redo)?;
    assert_eq!(s.project.name, copy["name"]);
    s.perform(Action::Undo)?;
    s.save(false, None);
    let link = s.projects.link.as_ref().unwrap();
    let save = link.test_post(json!({"type":"poll"}));
    assert_eq!(save["id"], "desktop-other");
    assert_eq!(save["file"]["project"]["name"], copy["name"]);
    link.test_post(json!({"type":"result","item":copy}));
    s.poll_projects(&Context::default());
    assert_eq!(s.projects.items.len(), 2);
    assert_ne!(s.projects.items[0].name, s.projects.items[1].name);
    Ok(())
}
#[test]
fn distinct_copy_names_and_account_scoped_reconnect() -> Result<()> {
    let mut s = client()?;
    let list = &mut s.projects;
    assert_eq!(list.copy_name("Afterglow"), "Afterglow (copy)");
    let mut copy = list.items[0].clone();
    copy.name = "Afterglow (copy)".into();
    list.items.push(copy);
    assert_eq!(list.copy_name("Afterglow"), "Afterglow (copy 2)");
    let mut numbered = list.items[0].clone();
    numbered.name = "Afterglow (copy 2)".into();
    list.items.push(numbered);
    assert_eq!(list.copy_name("Afterglow (copy 2)"), "Afterglow (copy 3)");
    assert_eq!(
        list.copy_name("Song (copy live)"),
        "Song (copy live) (copy)"
    );
    assert!(list.copy_name(&"🎵".repeat(70)).len() <= 256);
    list.disconnected();
    assert!(!list.linked());
    list.resume("synthetic-a");
    assert_eq!(list.linked.as_ref().unwrap().revision, "abc");
    list.disconnected();
    list.resume("synthetic-b");
    assert!(!list.linked());
    Ok(())
}
#[test]
fn reopened_cloud_binding_requires_its_owner_and_keeps_the_revision() -> Result<()> {
    let s = client()?;
    let bytes = serde_json::to_vec(&s.projects.binding())?;
    let mut reopened = Projects::new(true);
    let mut binding: Binding = serde_json::from_slice(&bytes)?;
    assert!(binding.valid());
    reopened.exchange(&mut binding);
    assert!(!reopened.linked() && reopened.awaiting_link());
    assert_eq!(serde_json::to_vec(&reopened.binding())?, bytes);
    reopened.resume("synthetic-a");
    assert!(reopened.linked() && !reopened.awaiting_link());
    assert_eq!(reopened.linked.as_ref().unwrap().revision, "abc");
    let mut invalid = serde_json::from_slice::<Binding>(&bytes)?;
    invalid.0.as_mut().unwrap().1.id = "other/path".into();
    assert!(!invalid.valid());
    Ok(())
}
#[test]
fn autosave_only_updates_the_linked_song_and_pauses_on_conflict() -> Result<()> {
    let mut s = client()?;
    let ctx = Context::default();
    s.project.name = "edited".into();
    s.dirty = true;
    s.projects.edited();
    s.poll_projects(&ctx);
    assert!(!s.projects.saving());
    s.projects.auto_at = Some(Instant::now());
    s.poll_projects(&ctx);
    assert!(s.projects.auto_saving);
    let link = s.projects.link.as_ref().unwrap();
    let cmd = link.test_post(json!({"type":"poll"}));
    assert_eq!(cmd["id"], "desktop-song");
    assert_eq!(cmd["revision"], "abc");
    assert_eq!(cmd["file"]["project"]["name"], "edited");
    link.test_post(json!({"type":"error","message":"Conflict"}));
    s.poll_projects(&ctx);
    assert!(s.dirty && s.error.is_none() && s.projects.blocked());
    s.projects.auto_at = Some(Instant::now());
    s.poll_projects(&ctx);
    assert!(!s.projects.saving());
    s.projects.unlink();
    s.projects.auto_at = Some(Instant::now());
    s.poll_projects(&ctx);
    assert!(!s.projects.saving());
    Ok(())
}
#[test]
fn immediate_switch_waits_for_the_cloud_revision_and_does_not_repeat_a_conflict() -> Result<()> {
    let mut s = client()?;
    s.project.name = "Final take".into();
    s.dirty = true;
    s.projects.edited();
    let ctx = Context::default();
    assert!(s.sync_before_switch(Action::New));
    assert!(s.action.is_none());
    let link = s.projects.link.as_ref().unwrap();
    let save = link.test_post(json!({"type":"poll"}));
    assert_eq!(save["revision"], "abc");
    let mut updated = record();
    updated["revision"] = json!("v2");
    updated["name"] = json!("Final take");
    link.test_post(json!({"type":"result","item":updated}));
    s.poll_projects(&ctx);
    assert_eq!(s.projects.linked.as_ref().unwrap().revision, "v2");
    assert!(matches!(s.action.take(), Some(Action::New)));
    assert!(!s.dirty && !s.sync_before_switch(Action::New));
    s.project.name = "A later take".into();
    s.dirty = true;
    assert!(s.sync_before_switch(Action::Close));
    let link = s.projects.link.as_ref().unwrap();
    assert_eq!(link.test_post(json!({"type":"poll"}))["revision"], "v2");
    link.test_post(json!({"type":"error","message":"Conflict"}));
    s.poll_projects(&ctx);
    assert!(matches!(s.action.take(), Some(Action::Close)));
    assert!(s.dirty && !s.sync_before_switch(Action::Close));
    Ok(())
}
#[test]
fn browser_only_recovery_has_a_refresh_action() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    s.projects.open = true;
    s.projects.local_only = true;
    s.projects.account = "This browser".into();
    s.projects.source = Source::Browser;
    for _ in 0..3 {
        let _ = ctx.run(RawInput::default(), |ctx| s.project_window(ctx));
    }
    let out = ctx.run(RawInput::default(), |ctx| s.project_window(ctx));
    assert!(
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, Shape::Text(t) if t.galley.text()=="Refresh"))
    );
}

fn record() -> Value {
    json!({"id":"desktop-song","name":"Afterglow","bpm":96,"legacy":false,"revision":"abc"})
}
#[test]
fn save_uses_the_submitted_snapshot_and_never_clears_a_new_edit() -> Result<()> {
    let mut s = studio();
    let file = files::cloud_file(&s.project)?;
    let (copy, old) = files::from_cloud(file)?;
    assert!(!old && copy == s.project);
    s.projects.request = Some(Request::Save(Box::new(copy), Some(Action::Close)));
    s.project.name = "Still writing".into();
    s.received(json!({"type":"result","item":record()}))?;
    assert!(s.dirty && s.projects.linked() && !s.closing);
    assert!(matches!(s.action, Some(Action::Close)));
    s.reset(Project::default(), None);
    assert!(!s.projects.linked());
    Ok(())
}

#[test]
fn old_project_opens_as_a_copy_and_missing_audio_stays_marked() -> Result<()> {
    let mut s = studio();
    let mut song: Song = serde_json::from_value(record())?;
    song.legacy = true;
    let (project, old) = files::from_cloud(json!({
        "format": "vibe-project",
        "version": 1,
        "project": {
            "name": "Restore me",
            "bpm": 110,
            "tracks": [{
                "kind": "audio",
                "name": "Voice",
                "clips": [{
                    "type": "audio",
                    "name": "Take 1",
                    "length": 8,
                    "sampleId": "gone"
                }]
            }]
        },
        "samples": [{"meta": {"id": "gone"}, "data": "AA=="}]
    }))?;
    assert!(old);
    s.projects.ready = Some((song, project));
    s.open_received()?;
    assert!(s.dirty && !s.projects.linked() && s.path.is_none());
    assert_eq!(s.project.name, "Restore me");
    assert!(
        s.project
            .cues
            .iter()
            .any(|c| c.text.starts_with("Missing web audio"))
    );
    assert!(s.error.as_deref().unwrap().contains("unreadable"));
    Ok(())
}
#[test]
fn opening_a_download_preserves_the_unsaved_project_in_its_tab() -> Result<()> {
    let mut s = studio();
    let (tx, rx) = mpsc::channel();
    tx.send(Ok((Project::default(), false)))
        .unwrap_or_else(|_| panic!("closed"));
    s.projects.decode = Some((serde_json::from_value(record())?, rx));
    s.project.name = "Keep this edit".into();
    s.dirty = true;
    s.finish_download()?;
    assert!(matches!(s.action, Some(Action::OpenCloud)));
    let ctx = Context::default();
    theme(&ctx);
    let mut frame = eframe::Frame::_new_kittest();
    let _ = ctx.run(RawInput::default(), |ctx| {
        eframe::App::update(&mut s, ctx, &mut frame)
    });
    assert!(s.pending.is_none());
    assert_eq!(s.project_count(), 2);
    assert!(s.projects.linked());
    s.switch_project(0);
    assert_eq!(s.project.name, "Keep this edit");
    assert!(s.dirty && !s.projects.linked());
    Ok(())
}
