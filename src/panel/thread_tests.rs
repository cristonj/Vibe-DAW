//! Deliver deterministic replies directly to the UI. No client is started, even
//! if a test leaves an automatic follow-up in the queue.
use super::*;
use crate::model::{History, Selection, Sound, Track};

#[test]
fn sidebar_searches_titles_and_transcripts() {
    let mut a = Producer::default().fresh();
    a.chat_name = "Final Chorus".into();
    a.history.push(Turn {
        question: "Tame the cymbals".into(),
        answer: "Lowered the overheads".into(),
        mode: Mode::Ask,
        provider: Provider::OpenAI,
        worked_secs: None,
        origin: String::new(),
        shared: false,
        work: Default::default(),
    });
    for term in ["chorus", "cymbals", "overheads"] {
        assert!(a.matches_query(term));
    }
    assert!(!a.matches_query("bass"));
}

#[test]
fn sidebar_pins_first_and_separates_archived_threads() {
    let mut a = Producer::default().fresh();
    let other = a.fresh();
    let id = other.id();
    a.chats.push(other);
    a.edit_thread(id, ThreadEdit::Pin);
    assert_eq!(a.list_threads(false).next().unwrap().id(), id);
    a.edit_thread(id, ThreadEdit::Archive);
    assert_eq!(a.list_threads(false).count(), 1);
    assert_eq!(a.list_threads(true).next().unwrap().id(), id);
    a.edit_thread(id, ThreadEdit::Archive);
    assert_eq!(a.list_threads(true).count(), 0);
}

#[test]
fn sidebar_metadata_survives_restore_and_older_records() {
    let mut a = Producer::default().fresh();
    a.edit_thread(a.id(), ThreadEdit::Rename("  Drum pass  ".into()));
    a.edit_thread(a.id(), ThreadEdit::Pin);
    a.edit_thread(a.id(), ThreadEdit::Archive);
    let mut data = serde_json::to_value(a.archive().unwrap()).unwrap();
    data["threads"][0]["future"] = true.into();
    for legacy in [false, true] {
        if legacy {
            let record = data["threads"][0].as_object_mut().unwrap();
            for key in ["starred", "archived", "updated"] {
                record.remove(key);
            }
        }
        let mut restored = a.fresh();
        restored
            .load_threads(serde_json::from_value(data.clone()).unwrap())
            .unwrap();
        assert_eq!(restored.caption(), "Drum pass");
        assert_eq!(restored.favorite(), !legacy);
        assert_eq!(restored.archived(), !legacy);
    }
}

pub(super) type Requests = std::sync::mpsc::Sender<(Request, Reply)>;
type Reply = std::sync::mpsc::Sender<anyhow::Result<Output>>;

struct Song {
    producer: Producer,
    project: Project,
    undo: History,
}

impl Song {
    fn new(name: &str) -> Self {
        Self {
            producer: Producer::default().fresh(),
            project: Project {
                name: name.into(),
                ..Project::default()
            },
            undo: History::default(),
        }
    }

    fn start(&mut self, prompt: &str) -> Reply {
        let a = &mut self.producer;
        assert!(!a.pinned());
        a.mode = Mode::Edit;
        a.outdated = false;
        a.asked = Some(self.project.clone());
        let (job, tx) = Job::fixture();
        a.chain = Some(a.chain_for(&Request {
            attachments: vec![],
            focus: Default::default(),
            project: self.project.clone(),
            track: 0,
            clip: None,
            note: None,
            beat: 0.,
            screen: String::new(),
            skills: a.active_skills(),
            ask: a.mode != Mode::Edit,
            audio: false,
            prompt: prompt.into(),
            history: vec![],
            conversation: None,
        }));
        a.sent = prompt.into();
        a.sending = true;
        a.job = Some(job);
        tx
    }

    fn tick(&mut self, visible: bool, can_edit: bool) -> bool {
        self.producer
            .drive(
                &Context::default(),
                &mut self.project,
                &mut self.undo,
                Selection::default(),
                visible,
                can_edit,
            )
            .0
    }

    fn switch_to(&mut self, parked: &mut Self) {
        self.producer.exchange(&mut parked.producer);
        std::mem::swap(&mut self.project, &mut parked.project);
        std::mem::swap(&mut self.undo, &mut parked.undo);
    }

    /// What Producer's draft looks like after its newest batch of edits.
    fn draft(&mut self, edit: impl FnOnce(&mut Project)) -> Project {
        let a = &self.producer;
        let mut song = a
            .landed
            .as_ref()
            .map(|l| l.draft.clone())
            .or(a.asked.clone())
            .unwrap();
        edit(&mut song);
        self.producer.draft = Some(song.clone());
        song
    }
    fn finish(&self, tx: &Reply, message: &str, base: Project, project: Project) {
        let reply = Proposal {
            message: message.into(),
            changes: vec!["Changed".into()],
            checks: vec![],
            actions: vec![],
            base,
            project,
        };
        assert!(tx.send(Ok(Output::Reply(reply))).is_ok());
    }

    fn follow_up(&mut self, prompt: &str) {
        let a = &mut self.producer;
        assert!(a.can_chain());
        a.prompt = prompt.into();
        a.enqueue_followup(Default::default());
        assert!(a.prompt.is_empty());
    }
}

fn reply(source: &Project, bpm: u16) -> anyhow::Result<Output> {
    let json = serde_json::json!({
        "message": format!("Set {bpm} BPM"),
        "edits":[
            {"op":"tempo","bpm":bpm},
            {"op":"cue","start":0,"text":format!("Take {bpm}"),"lyric":false}
        ],
    });
    Ok(Output::Reply(Proposal::parse(
        &json.to_string(),
        source,
        false,
    )?))
}

#[test]
fn elapsed_time_stops_with_the_reply_and_survives_a_restart() {
    let mut song = Song::new("Session");
    let tx = song.start("Try 110");
    song.producer.started = Some(Instant::now() - Duration::from_secs(600));
    assert!(tx.send(reply(&song.project, 110)).is_ok());
    assert!(!song.tick(false, false) && song.producer.pending.is_some());
    assert!(song.producer.started.is_none());
    let elapsed = song.producer.history[0].worked_secs.unwrap();
    assert!((600..605).contains(&elapsed));
    let saved = serde_json::to_vec(&song.producer.archive().unwrap()).unwrap();
    let mut restored = Song::new("Session");
    restored
        .producer
        .load_threads(serde_json::from_slice(&saved).unwrap())
        .unwrap();
    assert_eq!(restored.producer.history[0].worked_secs, Some(elapsed));
}

#[test]
fn out_of_order_project_replies_follow_their_own_song() {
    let mut active = Song::new("Slow song");
    let mut parked = Song::new("Fast song");
    let first = active.start("Half time");
    let late_reply = reply(&active.project, 80);
    active.switch_to(&mut parked);
    let second = active.start("Double time");
    assert!(second.send(reply(&active.project, 160)).is_ok());
    assert!(!parked.tick(false, true));
    assert!(active.tick(true, true));
    assert!(parked.producer.is_running() && !parked.undo.can_undo());
    assert!(first.send(late_reply).is_ok());
    assert!(parked.tick(false, true));
    assert!(!active.tick(true, true));
    assert!(parked.producer.unread && !active.producer.unread);
    active.switch_to(&mut parked);
    assert!(!active.producer.unread);
    for (s, name, prompt, tempo) in [
        (&active, "Slow song", "Half time", 80.),
        (&parked, "Fast song", "Double time", 160.),
    ] {
        assert_eq!(s.project.name, name);
        assert_eq!(s.project.bpm, tempo);
        assert_eq!(s.project.cues[0].text, format!("Take {tempo}"));
        assert_eq!(s.producer.history.len(), 1);
        assert_eq!(s.producer.history[0].question, prompt);
        assert!(
            s.producer.history[0]
                .answer
                .contains(&format!("{tempo} BPM"))
        );
    }
}

#[test]
fn simultaneous_threads_on_one_song_both_land() {
    let mut s = Song::new("Two takes");
    let old_id = s.producer.id();
    let older = s.start("Slow down");
    s.producer.new_chat();
    let foreground = s.start("Speed up");
    assert!(older.send(reply(&s.project, 84)).is_ok());
    assert!(foreground.send(reply(&s.project, 132)).is_ok());
    // One commit per frame, so each stays its own undo step.
    assert!(s.tick(true, true));
    assert_eq!((s.project.bpm, s.project.cues.len()), (132., 1));
    s.producer.choose_thread(old_id);
    assert!(s.tick(true, true));
    // Both markers arrive. Two tempos cannot, so the song keeps its own.
    assert_eq!((s.project.bpm, s.project.cues.len()), (132., 2));
    assert!(s.producer.history[0].answer.contains("1 conflict"));
    assert!(!s.producer.outdated && s.producer.pending.is_none());
    for cues in [1, 0] {
        s.undo.step(&mut s.project, Selection::default(), false);
        assert_eq!(s.project.cues.len(), cues);
    }
    assert!(!s.undo.can_undo());
}

#[test]
fn a_result_lands_on_top_of_manual_edits_made_meanwhile() {
    let mut s = Song::new("Manual edit");
    s.project.tracks.push(Track::new("Keys", Sound::Keys));
    let tx = s.start("Push the tempo");
    let result = reply(&s.project, 142);
    s.project.tracks[0].volume_db = -9.;
    s.producer.invalidate();
    assert!(tx.send(result).is_ok());
    assert!(s.tick(false, true));
    assert_eq!((s.project.bpm, s.project.tracks[0].volume_db), (142., -9.));
}

fn versions(s: &mut Song) -> Vec<String> {
    s.undo.versions.flush();
    crate::versions::drain();
    let ctx = eframe::egui::Context::default();
    s.undo.versions.poll(&ctx, true).unwrap();
    let rows = s.undo.versions.rows.iter();
    rows.rev().map(|(_, c)| c.summary.clone()).collect()
}

#[test]
fn edits_land_as_they_are_made_and_undo_together() {
    let mut s = Song::new("Live");
    s.project.tracks.push(Track::new("Keys", Sound::Keys));
    let before = s.project.clone();
    let tx = s.start("Brighter and faster");
    s.draft(|p| p.bpm = 128.);
    assert!(!s.tick(true, false), "never while the pointer is down");
    assert!(s.tick(true, true));
    assert!(s.producer.is_running() && s.project.bpm == 128.);
    assert_eq!(s.producer.take_replaced().unwrap().bpm, before.bpm);
    assert!(!s.tick(true, true), "nothing new since");
    s.draft(|p| p.tracks[0].cutoff = 9000.);
    assert!(s.tick(true, true));
    let last = s.draft(|p| p.tracks[0].pan = 0.3);
    s.producer.draft = None;
    s.finish(&tx, "Brighter", before.clone(), last.clone());
    assert!(s.tick(true, true));
    assert_eq!(s.project, last);
    assert_eq!(versions(&mut s), ["Starting point", "Brighter"]);
    let work = &s.producer.history[0].work;
    assert!(work.summary.as_ref().unwrap().contains("128 BPM"));
    s.undo.step(&mut s.project, Selection::default(), false);
    assert!(s.project == before && !s.undo.can_undo());
}

#[test]
fn musician_and_producer_can_edit_at_the_same_time() {
    let mut s = Song::new("Together");
    s.project.tracks.push(Track::new("Keys", Sound::Keys));
    let before = s.project.clone();
    let tx = s.start("Work on the groove");
    s.draft(|p| p.bpm = 128.);
    assert!(s.tick(true, true));
    // A fader move in the middle of the turn, then an undo of it later on.
    let old = s.project.clone();
    s.project.tracks[0].volume_db = -9.;
    s.undo.versions.edit(&old, &s.project, None);
    s.undo.record(old, Selection::default(), false);
    s.producer.invalidate();
    let last = s.draft(|p| p.swing = 0.4);
    assert!(s.tick(true, true));
    assert_eq!(
        (
            s.project.bpm,
            s.project.swing,
            s.project.tracks[0].volume_db
        ),
        (128., 0.4, -9.)
    );
    s.finish(&tx, "Swung", before.clone(), last);
    s.tick(true, true);
    assert_eq!(s.project.tracks[0].volume_db, -9.);
    assert!(!s.producer.history[0].answer.contains("conflict"));
    assert_eq!(versions(&mut s).last().unwrap(), "Swung");
    for (swing, volume) in [(0., -9.), (0., before.tracks[0].volume_db)] {
        s.undo.step(&mut s.project, Selection::default(), false);
        let now = (s.project.swing, s.project.tracks[0].volume_db);
        assert_eq!(now, (swing, volume));
    }
    s.undo.step(&mut s.project, Selection::default(), false);
    assert!(s.project == before && !s.undo.can_undo());
}

#[test]
fn stopping_keeps_the_edits_already_made_as_one_undo_step() {
    let mut s = Song::new("Stopped");
    let before = s.project.clone();
    let _tx = s.start("Rework everything");
    s.draft(|p| p.bpm = 128.);
    assert!(s.tick(true, true));
    let id = s.producer.id();
    s.producer.stop_thread(id);
    assert!(s.producer.note.as_ref().unwrap().contains("in the song"));
    assert!(!s.tick(true, true) && s.producer.landed.is_none());
    assert_eq!(s.project.bpm, 128.);
    assert_eq!(versions(&mut s), ["Starting point", "Edits in progress"]);
    s.undo.step(&mut s.project, Selection::default(), false);
    assert!(s.project == before && !s.undo.can_undo());
}

#[test]
fn staged_alternatives_leave_no_trace_in_the_undo_history() {
    let mut s = Song::new("Two ideas");
    let before = s.project.clone();
    let tx = s.start("Two takes");
    s.draft(|p| p.bpm = 128.);
    assert!(s.tick(true, true));
    // Staging one resets the draft to the original song.
    s.producer.draft = Some(before.clone());
    assert!(s.tick(true, true) && s.project == before);
    s.finish(&tx, "Two takes", before.clone(), before.clone());
    assert!(!s.tick(true, true) && s.project == before);
    assert!(!s.undo.can_undo());
}

#[test]
fn stopping_a_background_thread_keeps_both_queues_and_the_other_job() {
    let mut s = Song::new("Isolated stop");
    let id = s.producer.id();
    let stopped = s.start("Original");
    s.follow_up("Later automatically");
    s.producer.queue.push("Manual draft".into());
    s.producer.prompt = "Still typing".into();
    s.producer.new_chat();
    let other = s.start("Try a different tempo");
    s.producer.stop_thread(id);
    assert!(stopped.send(reply(&s.project, 77)).is_err());
    assert!(s.producer.is_running());
    assert!(other.send(reply(&s.project, 128)).is_ok());
    assert!(s.tick(true, true));
    assert_eq!(s.project.bpm, 128.);
    s.producer.choose_thread(id);
    assert!(!s.tick(true, true));
    let a = &mut s.producer;
    assert!(!a.busy() && a.chain.is_none() && a.history.is_empty());
    assert_eq!(a.followups.len(), 1);
    assert_eq!(a.followups[0].0, "Later automatically");
    assert_eq!(a.prompt, "Still typing");
    a.restore_stopped();
    assert_eq!(a.prompt, "Original");
    assert_eq!(a.queue, ["Manual draft", "Still typing"]);
}

#[test]
fn a_reply_waits_for_the_pointer_and_its_edits_are_one_undo_step() {
    let mut s = Song::new("Hold");
    let before = s.project.clone();
    let tx = s.start("What tempo works?");
    assert!(tx.send(reply(&before, 110)).is_ok());
    assert!(!s.tick(true, false));
    assert!(s.project == before && !s.undo.can_undo());
    assert!(s.tick(true, true));
    assert_eq!((s.project.bpm, s.project.cues.len()), (110., 1));
    s.undo.step(&mut s.project, Selection::default(), false);
    assert!(s.project == before && !s.undo.can_undo());
}

#[test]
fn reopening_saved_threads_restores_drafts_without_restarting() {
    let mut s = Song::new("Draft recall");
    let done = s.start("Is the intro long enough?");
    assert!(done.send(reply(&s.project, 99)).is_ok());
    s.tick(true, true);
    s.producer.starred = true;
    s.producer.new_chat();
    s.producer.mode = Mode::Edit;
    let _running = s.start("Add a new bridge");
    s.follow_up("Shorten the outro");
    s.producer.prompt = "Try a counterline".into();
    s.producer.queue.push("Check the groove".into());
    let saved = serde_json::to_vec(&s.producer.archive().unwrap()).unwrap();

    let mut reopened = Song::new("Draft recall");
    reopened
        .producer
        .load_threads(serde_json::from_slice(&saved).unwrap())
        .unwrap();
    assert!(!reopened.tick(true, true));
    let a = &mut reopened.producer;
    assert!(a.chain.is_none() && !a.has_work() && !a.busy());
    assert_eq!(a.followups.len(), 1);
    assert_eq!(a.followups[0].0, "Shorten the outro");
    assert_eq!(a.prompt, "Try a counterline");
    a.restore_stopped();
    assert_eq!(a.prompt, "Add a new bridge");
    assert_eq!(a.queue, ["Check the groove", "Try a counterline"]);
    assert_eq!(a.chats.len(), 1);
    let prior = &a.chats[0];
    assert!(prior.starred);
    assert_eq!(prior.history[0].question, "Is the intro long enough?");
}

#[test]
fn followups_run_in_order_on_the_latest_song_and_keep_the_unsent_draft() {
    let mut song = Song::new("Questions");
    let (requests, rx) = std::sync::mpsc::channel();
    song.producer.fixture = Some(requests);
    song.producer.connection = Some(Connected {
        model: "test".into(),
        ..Default::default()
    });
    let mut tx = song.start("First");
    song.follow_up("Second");
    song.producer.followups[0].1.focus.range = Some((4., 12.));
    song.follow_up("Third");
    song.producer.prompt = "Later".into();
    for (bpm, expected) in (110..).zip(["Second", "Third"]) {
        assert!(tx.send(reply(&song.project, bpm)).is_ok());
        song.tick(true, true);
        let (request, next) = rx.try_recv().unwrap();
        assert_eq!(request.project.bpm, f32::from(bpm));
        assert!(!request.ask);
        assert_eq!(request.prompt, expected);
        assert_eq!(
            request.focus.range,
            (expected == "Second").then_some((4., 12.))
        );
        assert_eq!(song.producer.prompt, "Later");
        tx = next;
    }
    assert!(song.producer.followups.is_empty());
}

#[test]
fn turn_checkpoint_survives_undo_eviction_and_serialization() {
    let mut song = Song::new("Revert");
    let tx = song.start("Speed up");
    assert!(tx.send(reply(&song.project, 144)).is_ok());
    assert!(song.tick(true, true));
    let work = &song.producer.history[0].work;
    let id = work.checkpoint.unwrap();
    assert!(work.summary.as_ref().unwrap().contains("144 BPM"));
    let saved = serde_json::to_string(work).unwrap();
    assert_eq!(
        serde_json::from_str::<conversations::Work>(&saved)
            .unwrap()
            .checkpoint,
        Some(id)
    );
    for _ in 0..70 {
        song.undo
            .record(song.project.clone(), Selection::default(), false)
    }
    crate::versions::drain();
    song.undo
        .versions
        .poll(&eframe::egui::Context::default(), true)
        .unwrap();
    let hash = song.undo.versions.turn(id).unwrap();
    song.undo.versions.restore(hash);
    crate::versions::drain();
    assert_eq!(
        song.undo
            .versions
            .poll(&eframe::egui::Context::default(), true)
            .unwrap()
            .unwrap()
            .bpm,
        144.
    );
}

#[test]
fn notes_survive_restart_and_actions_do_not() {
    let mut song = Song::new("Session");
    let tx = song.start("Select the bass");
    song.producer
        .notes()
        .push(crate::producer::memory::Note::song(
            "Plan",
            "Check the bridge",
        ));
    let p = Proposal::parse(
        r#"{"message":"Ready","actions":[{"action":"select","track":1}]}"#,
        &song.project,
        false,
    )
    .unwrap();
    assert!(tx.send(Ok(Output::Reply(p))).is_ok());
    song.tick(false, true);
    assert_eq!(song.producer.take_commands().len(), 1);
    let mut saved = serde_json::to_value(song.producer.archive().unwrap()).unwrap();
    let mut restored = Producer::default();
    restored
        .load_threads(serde_json::from_value(saved.clone()).unwrap())
        .unwrap();
    assert_eq!(restored.notes()[0].text, "Check the bridge");
    assert!(restored.take_commands().is_empty());
    // Every thread of the song knows it, and another song does not.
    assert_eq!(restored.fresh().notes().len(), 1);
    restored.clear_project();
    assert!(restored.notes().is_empty());
    // Notes that threads kept for themselves up to 0.12 come along.
    saved["memory"] = serde_json::Value::Null;
    saved.as_object_mut().unwrap().remove("memory");
    saved["threads"][0]["producer_notes"] = "Lift the hook".into();
    restored
        .load_threads(serde_json::from_value(saved).unwrap())
        .unwrap();
    assert_eq!(restored.notes()[0].text, "Lift the hook");
}

#[test]
fn sent_attachments_stay_out_of_the_prompt_and_survive_in_history() {
    let mut song = Song::new("File");
    let tx = song.start("Remix this");
    song.producer.inputs.sent.push(
        crate::producer::attachments::File::new("riff.txt".into(), b"private".to_vec()).unwrap(),
    );
    assert!(tx.send(reply(&song.project, 108)).is_ok());
    song.tick(false, false);
    let turn = &song.producer.history[0];
    assert_eq!(turn.question, "Remix this");
    assert_eq!(turn.work.attachments, ["riff.txt"]);
    assert!(!serde_json::to_string(turn).unwrap().contains("private"));
    assert!(song.producer.inputs.sent.is_empty());
}

#[test]
fn track_links_only_appear_when_details_are_open() {
    let ctx = Context::default();
    let _studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let song = Project::demo();
    let mut work = conversations::Work::default();
    work.applied(&Project::default(), &song, 17);
    let history = History::default();
    let frame = |events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340., 640.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    cards::changes(ui, &song, &work, true, &mut vec![], &mut None, &history);
                });
            },
        )
    };
    let find = |out: &FullOutput, name: &str| {
        out.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == name => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    };
    let _ = frame(vec![]);
    for expanded in [false, true, false] {
        let out = frame(vec![]);
        assert!(find(&out, "Listen").is_some());
        for t in &song.tracks {
            assert_eq!(find(&out, &t.name).is_some(), expanded);
        }
        let pos = find(&out, "Details").unwrap();
        for pressed in [true, false] {
            let _ = frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
}

#[test]
fn queued_messages_keep_display_and_persist_their_own_selection_context() {
    let mut song = Song::new("Contexts");
    song.project = Project::demo();
    let (requests, rx) = std::sync::mpsc::channel();
    song.producer.fixture = Some(requests);
    song.producer.connection = Some(Connected {
        model: "test".into(),
        ..Default::default()
    });
    let mut first_focus = crate::producer::MessageFocus {
        focus: crate::producer::EditorFocus {
            range: Some((0., 16.)),
            ..Default::default()
        },
        track: 0,
        clip: Some(0),
        ..Default::default()
    };
    first_focus.label = crate::producer::focus_label(
        &song.project,
        &first_focus.focus,
        first_focus.track,
        first_focus.clip,
    );
    let mut second_focus = crate::producer::MessageFocus {
        focus: crate::producer::EditorFocus {
            range: Some((16., 32.)),
            ..Default::default()
        },
        track: 1,
        clip: Some(0),
        ..Default::default()
    };
    second_focus.label = crate::producer::focus_label(
        &song.project,
        &second_focus.focus,
        second_focus.track,
        second_focus.clip,
    );
    assert_ne!(first_focus.label, second_focus.label);
    assert!(first_focus.label.starts_with("Bars 1–4"));
    assert!(second_focus.label.starts_with("Bars 5–8"));

    let mut tx = song.start("First");
    song.producer.prompt = "Second".into();
    song.producer.enqueue_followup(first_focus.clone());
    song.producer.prompt = "Third".into();
    song.producer.enqueue_followup(second_focus.clone());

    // Archive and reload preserves each queued message's unique selection context.
    let saved = serde_json::to_vec(&song.producer.archive().unwrap()).unwrap();
    let mut restored = Producer::default();
    restored
        .load_threads(serde_json::from_slice(&saved).unwrap())
        .unwrap();
    assert_eq!(restored.followups.len(), 2);
    assert_eq!(restored.followups[0].1, first_focus);
    assert_eq!(restored.followups[1].1, second_focus);

    // Paint the queued messages and confirm both cached context labels are visible.
    let ctx = Context::default();
    let clips = std::collections::BTreeSet::new();
    let notes = std::collections::BTreeSet::new();
    let plans = picker::Plans::default();
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340., 640.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                conversations::user_message(
                    ui,
                    &song.producer.sent,
                    std::iter::empty(),
                    &song.producer.sent_context,
                );
                let sel = controls::ContextSelection {
                    clips: &clips,
                    notes: &notes,
                    range: None,
                    project: &song.project,
                    track: 0,
                    clip: None,
                    note: None,
                    beat: 0.,
                    screen: "",
                    capture_skills: false,
                    capture_model: false,
                    capture_insert: false,
                    plans: &plans,
                };
                cards::waiting(ui, &mut song.producer, &sel);
            });
        },
    );
    let painted: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert!(painted.iter().any(|s| s == &first_focus.label));
    assert!(painted.iter().any(|s| s == &second_focus.label));

    // Rename tracks before the queued turns run; each turn still keeps the context from when it was queued.
    song.project.tracks[0].name = "Renamed 0".into();
    song.project.tracks[1].name = "Renamed 1".into();
    for (bpm, expected_label) in (110..).zip([&first_focus.label, &second_focus.label]) {
        assert!(tx.send(reply(&song.project, bpm)).is_ok());
        song.tick(true, true);
        let (_, next) = rx.try_recv().unwrap();
        assert_eq!(&song.producer.sent_context, expected_label);
        tx = next;
    }
    assert!(tx.send(reply(&song.project, 112)).is_ok());
    song.tick(true, true);
    assert_eq!(song.producer.history.len(), 3);
    assert_eq!(song.producer.history[1].work.contexts, [first_focus.label]);
    assert_eq!(song.producer.history[2].work.contexts, [second_focus.label]);
}

#[test]
fn listening_cards_keep_their_checkpoints() {
    let mut s = Song::new("Compare");
    let tx = s.start("Faster");
    let json = r#"{"message":"Faster","edits":[{"op":"tempo","bpm":128}],"actions":[{"action":"listen","spots":[{"name":"Groove","from":0,"to":4}]}]}"#;
    let p = Proposal::parse(json, &s.project, false).unwrap();
    assert!(tx.send(Ok(Output::Reply(p))).is_ok());
    assert!(s.tick(true, true));
    assert!(
        s.producer.take_commands().is_empty(),
        "a card is no command"
    );
    versions(&mut s);
    s.tick(true, true);
    let work = &s.producer.history[0].work;
    let pair = s.undo.versions.turn_pair(work.checkpoint.unwrap()).unwrap();
    let card = &work.listen[0];
    let refs = (card.before_ref.clone(), card.after_ref.clone());
    assert_eq!(refs, (Some(pair.0), Some(pair.1)));
}

impl Song {
    /// Something the musician does, with its own undo step and checkpoint.
    fn edit(&mut self, edit: impl FnOnce(&mut Project)) {
        let old = self.project.clone();
        edit(&mut self.project);
        self.undo.versions.edit(&old, &self.project, None);
        self.undo.record(old, Selection::default(), false);
        self.producer.invalidate();
        versions(self);
    }
    /// A finished reply that set 128 BPM and offers a passage to compare.
    fn faster(name: &str) -> Self {
        let mut s = Self::new(name);
        s.project.tracks.push(Track::new("Keys", Sound::Keys));
        let tx = s.start("Faster");
        let json = r#"{"message":"Faster","edits":[{"op":"tempo","bpm":128}],"actions":[{"action":"listen","spots":[{"name":"Groove","from":0,"to":4}]}]}"#;
        let p = Proposal::parse(json, &s.project, false).unwrap();
        assert!(tx.send(Ok(Output::Reply(p))).is_ok());
        assert!(s.tick(true, true));
        versions(&mut s);
        s.tick(true, true);
        s
    }
    /// Presses Keep or Discard. Returns why nothing happened, if so.
    fn decide(&mut self, keep: bool) -> Option<String> {
        let turn = self.producer.history[0].work.checkpoint.unwrap();
        self.undo.versions.settle(turn, keep, &self.project);
        self.answer()
    }
    /// What the studio does once the answer is checked.
    fn answer(&mut self) -> Option<String> {
        crate::versions::drain();
        let ctx = Context::default();
        if let Some(song) = self.undo.versions.poll(&ctx, true).unwrap() {
            let turn = self.undo.versions.discarded.take().unwrap();
            self.undo.versions.applied.take().unwrap();
            let old = std::mem::replace(&mut self.project, song);
            self.undo.record(old, Selection::default(), false);
            self.undo.mark_discard(turn);
            self.producer.invalidate();
        }
        let trouble = self.undo.versions.settled[0].trouble.clone();
        self.tick(true, true);
        versions(self);
        trouble
    }
    fn decision(&self) -> Option<listen::Decision> {
        self.producer.history[0].work.decision
    }
    fn step(&mut self, redo: bool) {
        let step = self
            .undo
            .step(&mut self.project, Selection::default(), redo);
        assert!(step.is_some());
        self.tick(true, true);
    }
}

#[test]
fn discard_takes_back_one_turn_and_leaves_later_edits_alone() {
    use listen::Decision::Discarded;
    let mut s = Song::faster("Discard");
    let slow = Project::default().bpm;
    s.edit(|p| p.tracks[0].volume_db = -9.);
    let kept = s.project.clone();
    assert_eq!(s.decide(false), None);
    assert_eq!((s.project.bpm, s.project.tracks[0].volume_db), (slow, -9.));
    assert_eq!(s.decision(), Some(Discarded));

    // One undo returns all of it, and the card can be answered again.
    s.step(false);
    assert!(s.project == kept && s.decision().is_none());
    s.step(true);
    assert_eq!((s.project.bpm, s.decision()), (slow, Some(Discarded)));
    s.step(false);
    s.step(false);
    assert_eq!((s.project.bpm, s.decision()), (128., None));
    s.step(false);
    assert_eq!((s.project.bpm, s.decision()), (slow, Some(Discarded)));

    let saved = serde_json::to_vec(&s.producer.archive().unwrap()).unwrap();
    let mut restored = Producer::default();
    restored
        .load_threads(serde_json::from_slice(&saved).unwrap())
        .unwrap();
    let (old, new) = (&s.producer.history[0].work, &restored.history[0].work);
    assert_eq!(new.decision, Some(Discarded));
    assert_eq!(new.listen, old.listen);
}

#[test]
fn keep_changes_nothing_but_needs_the_edit_in_the_song() {
    let mut s = Song::faster("Keep");
    let slow = Project::default().bpm;
    let before = s.project.clone();
    assert_eq!(s.decide(true), None);
    assert_eq!(s.decision(), Some(listen::Decision::Kept));
    assert!(s.project == before);

    let mut s = Song::faster("Keep while editing");
    let turn = s.producer.history[0].work.checkpoint.unwrap();
    s.undo.versions.settle(turn, true, &s.project);
    let old = s.project.clone();
    s.project.bpm = slow;
    s.undo.versions.edit(&old, &s.project, None);
    assert!(s.answer().unwrap().contains("Try again"));
    assert_eq!(s.decision(), None);

    let mut s = Song::faster("Keep too late");
    s.edit(|p| p.bpm = slow);
    let why = s.decide(true).unwrap();
    assert!(why.contains("no longer in the song"), "{why}");
    assert_eq!(s.decision(), None);
}

#[test]
fn discard_refuses_to_overwrite_a_later_change() {
    let mut s = Song::faster("Overlap");
    s.edit(|p| p.bpm = 140.);
    let why = s.decide(false).unwrap();
    assert!(why.contains("nothing was discarded"), "{why}");
    assert_eq!((s.project.bpm, s.decision()), (140., None));
    // The edit is still in there somewhere, so keeping it is fine.
    assert_eq!(s.decide(true), None);

    // The song moved on while the answer was being worked out.
    let mut s = Song::faster("Race");
    let turn = s.producer.history[0].work.checkpoint.unwrap();
    s.undo.versions.settle(turn, false, &s.project);
    let old = s.project.clone();
    s.project.swing = 0.4;
    s.undo.versions.edit(&old, &s.project, None);
    assert!(s.answer().unwrap().contains("Try again"));
    assert_eq!((s.project.bpm, s.project.swing), (128., 0.4));
}

#[test]
fn discard_spares_what_the_musician_did_during_the_turn() {
    for meter in [false, true] {
        let mut s = Song::new("Split");
        s.project.tracks.push(Track::new("Keys", Sound::Keys));
        let before = s.project.clone();
        let tx = s.start("Work on the groove");
        s.draft(|p| p.bpm = 128.);
        assert!(s.tick(true, true));
        s.edit(|p| p.tracks[0].volume_db = -9.);
        let last = s.draft(|p| {
            p.swing = 0.4;
            if meter {
                let waltz = crate::model::Signature::new(3, 4);
                p.set_meter(1, Some(waltz)).unwrap();
            }
        });
        assert!(s.tick(true, true));
        s.finish(&tx, "Swung", before.clone(), last);
        s.tick(true, true);
        versions(&mut s);
        s.producer.history[0].work.listen = vec![listen::ListenCard::default()];
        assert_eq!(s.decide(false), None);
        let mut expected = before;
        expected.tracks[0].volume_db = -9.;
        assert!(s.project == expected);
        assert_eq!(s.decision(), Some(listen::Decision::Discarded));
    }
}
