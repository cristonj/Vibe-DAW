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

    fn start(&mut self, permission: Permission, prompt: &str) -> Reply {
        let a = &mut self.producer;
        assert!(!a.pinned());
        a.set_permission(permission);
        let (job, tx) = Job::fixture();
        a.chain = a.chain_for(&Request {
            attachments: vec![],
            focus: Default::default(),
            project: self.project.clone(),
            track: 0,
            clip: None,
            note: None,
            beat: 0.,
            skills: a.active_skills(),
            ask: a.mode != Mode::Edit,
            audio: false,
            prompt: prompt.into(),
            history: vec![],
            conversation: None,
        });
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
fn elapsed_time_stops_before_review_and_survives_a_restart() {
    let mut song = Song::new("Session");
    let tx = song.start(Permission::Review, "Try 110");
    song.producer.started = Some(Instant::now() - Duration::from_secs(600));
    assert!(tx.send(reply(&song.project, 110)).is_ok());
    song.tick(false, true);
    assert!(song.producer.pending.is_some());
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
    let first = active.start(Permission::AutoEdit, "Half time");
    let late_reply = reply(&active.project, 80);
    active.switch_to(&mut parked);
    let second = active.start(Permission::AutoEdit, "Double time");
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
    let older = s.start(Permission::AutoEdit, "Slow down");
    s.producer.new_chat();
    assert_eq!(s.producer.permission, Permission::AutoEdit);
    let foreground = s.start(Permission::AutoEdit, "Speed up");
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
    for permission in [Permission::AutoEdit, Permission::Review] {
        let mut s = Song::new("Manual edit");
        s.project.tracks.push(Track::new("Keys", Sound::Keys));
        let tx = s.start(permission, "Push the tempo");
        let result = reply(&s.project, 142);
        s.project.tracks[0].volume_db = -9.;
        assert!(!s.producer.invalidate());
        assert!(tx.send(result).is_ok());
        let applied = s.tick(false, true);
        assert_eq!(applied, permission == Permission::AutoEdit);
        if applied {
            assert_eq!(s.project.bpm, 142.);
            assert!(s.undo.can_undo());
        } else {
            let mut p = s.producer.pending.take().unwrap();
            assert!(s.producer.outdated);
            p.rebase(&s.project);
            assert_eq!(p.project.bpm, 142.);
            assert_eq!(p.project.tracks[0].volume_db, -9.);
        }
        assert_eq!(s.project.tracks[0].volume_db, -9.);
    }
}

#[test]
fn stopping_a_background_thread_keeps_both_queues_and_the_other_job() {
    let mut s = Song::new("Isolated stop");
    let id = s.producer.id();
    let stopped = s.start(Permission::AutoEdit, "Original");
    s.follow_up("Later automatically");
    s.producer.queue.push("Manual draft".into());
    s.producer.prompt = "Still typing".into();
    s.producer.new_chat();
    let other = s.start(Permission::Review, "Try a different tempo");
    s.producer.stop_thread(id);
    assert!(stopped.send(reply(&s.project, 77)).is_err());
    assert!(s.producer.is_running());
    assert!(other.send(reply(&s.project, 128)).is_ok());
    assert!(!s.tick(true, true));
    assert_eq!(s.producer.preview().unwrap().bpm, 128.);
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
fn only_auto_edit_may_commit_a_reply_and_its_edits_are_one_undo_step() {
    for permission in [
        Permission::ReadOnly,
        Permission::Review,
        Permission::AutoEdit,
    ] {
        let mut s = Song::new("Permission check");
        let before = s.project.clone();
        let tx = s.start(permission, "What tempo works?");
        if permission == Permission::ReadOnly {
            assert_eq!(s.producer.mode, Mode::Ask);
        }
        // Inject an edit even for read-only, bypassing the normal Ask parser check.
        assert!(tx.send(reply(&before, 110)).is_ok());
        assert!(!s.tick(true, false));
        assert!(s.project == before && !s.undo.can_undo());
        let auto = permission == Permission::AutoEdit;
        assert_eq!(s.tick(true, true), auto);
        assert_eq!(
            s.producer.preview().is_some(),
            permission == Permission::Review
        );
        if auto {
            assert_eq!(s.project.bpm, 110.);
            assert_eq!(s.project.cues.len(), 1);
            assert!(
                s.undo
                    .step(&mut s.project, Selection::default(), false)
                    .is_some()
            );
        }
        assert!(s.project == before && !s.undo.can_undo());
    }
}

#[test]
fn reopening_saved_threads_restores_drafts_without_restarting_or_granting_auto_edit() {
    let mut s = Song::new("Draft recall");
    let done = s.start(Permission::ReadOnly, "Is the intro long enough?");
    assert!(done.send(reply(&s.project, 99)).is_ok());
    s.tick(true, true);
    s.producer.starred = true;
    s.producer.new_chat();
    s.producer.mode = Mode::Edit;
    let _running = s.start(Permission::AutoEdit, "Add a new bridge");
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
    assert_eq!(a.permission, Permission::AutoEdit);
    assert!(a.chain.is_none() && !a.has_work() && !a.busy());
    assert_eq!(a.followups.len(), 1);
    assert_eq!(a.followups[0].0, "Shorten the outro");
    assert_eq!(a.prompt, "Try a counterline");
    a.restore_stopped();
    assert_eq!(a.prompt, "Add a new bridge");
    assert_eq!(a.queue, ["Check the groove", "Try a counterline"]);
    assert_eq!(a.chats.len(), 1);
    let prior = &a.chats[0];
    assert_eq!(prior.permission, Permission::ReadOnly);
    assert!(prior.starred && prior.needs_review());
    assert_eq!(prior.history[0].question, "Is the intro long enough?");
}

fn autonomous(passes: u8) -> (Song, std::sync::mpsc::Receiver<(Request, Reply)>) {
    let mut s = Song::new("Polish");
    let (requests, rx) = std::sync::mpsc::channel();
    let a = &mut s.producer;
    a.fixture = Some(requests);
    a.connection = Some(Connected {
        model: "test".into(),
        ..Default::default()
    });
    a.set_permission(Permission::AutoEdit);
    a.passes = passes;
    a.prompt = "Develop the chorus.".into();
    a.request(Request {
        attachments: vec![],
        focus: Default::default(),
        project: s.project.clone(),
        track: 0,
        clip: None,
        note: None,
        skills: Skills::default(),
        beat: 0.,
        audio: false,
        ask: false,
        prompt: a.prompt.clone(),
        history: vec![],
        conversation: None,
    });
    (s, rx)
}
#[test]
fn automatic_passes_use_latest_project_stop_on_limit_and_preserve_composer() {
    let (mut s, rx) = autonomous(3);
    s.producer.prompt = "Not sent".into();
    for (index, bpm) in [100., 112., 116.].into_iter().enumerate() {
        let (request, reply_to) = rx.try_recv().expect("one approved request");
        assert_eq!(request.project.bpm, bpm);
        assert_eq!(request.history.len(), index);
        assert!(!request.audio && !request.ask);
        let updated = [112, 116, 120][index];
        assert!(reply_to.send(reply(&request.project, updated)).is_ok());
        assert!(s.tick(false, true));
        assert_eq!(s.producer.prompt, "Not sent");
    }
    assert!(rx.try_recv().is_err() && !s.producer.busy());
    assert_eq!(s.project.bpm, 120.);
    for bpm in [116., 112., 100.] {
        s.undo
            .step(&mut s.project, Selection::default(), false)
            .unwrap();
        assert_eq!(s.project.bpm, bpm);
    }
}
#[test]
fn no_edits_ends_passes_and_an_explicit_followup_replaces_the_remainder() {
    let (mut s, rx) = autonomous(3);
    let (request, tx) = rx.try_recv().unwrap();
    assert!(
        tx.send(Ok(Output::Reply(Proposal {
            message: "Done".into(),
            changes: vec![],
            notes: None,
            checks: vec![],
            actions: vec![],
            base: request.project.clone(),
            project: request.project
        })))
        .is_ok()
    );
    assert!(!s.tick(false, true) && rx.try_recv().is_err());
    let (mut s, rx) = autonomous(3);
    let (request, tx) = rx.try_recv().unwrap();
    s.follow_up("Only the intro now");
    s.producer.queue.push("Manual draft".into());
    assert!(tx.send(reply(&request.project, 122)).is_ok());
    assert!(s.tick(false, true));
    let (r, tx) = rx.try_recv().unwrap();
    assert_eq!(r.prompt, "Only the intro now");
    assert_eq!(r.project.bpm, 122.);
    assert!(tx.send(reply(&r.project, 128)).is_ok());
    assert!(s.tick(false, true) && rx.try_recv().is_err());
    assert_eq!(s.producer.prompt, "Manual draft");
}

#[test]
fn read_only_followups_run_in_order_and_keep_the_unsent_draft() {
    let mut song = Song::new("Questions");
    let (requests, rx) = std::sync::mpsc::channel();
    song.producer.fixture = Some(requests);
    song.producer.connection = Some(Connected {
        model: "test".into(),
        ..Default::default()
    });
    let mut tx = song.start(Permission::ReadOnly, "First");
    song.follow_up("Second");
    song.producer.followups[0].1.focus.range = Some((4., 12.));
    song.follow_up("Third");
    song.producer.prompt = "Later".into();
    for expected in ["Second", "Third"] {
        assert!(
            tx.send(Ok(Output::Reply(Proposal {
                message: "Answer".into(),
                changes: vec![],
                notes: None,
                checks: vec![],
                actions: vec![],
                base: song.project.clone(),
                project: song.project.clone()
            })))
            .is_ok()
        );
        song.tick(true, true);
        let (request, next) = rx.try_recv().unwrap();
        assert!(request.ask);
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
    let tx = song.start(Permission::AutoEdit, "Speed up");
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
fn notes_survive_restart_and_actions_wait_for_acceptance() {
    for permission in [Permission::Review, Permission::AutoEdit] {
        let mut song = Song::new("Session");
        let tx = song.start(permission, "Select the bass");
        let p=Proposal::parse(r#"{"message":"Ready","notes":"Check the bridge","actions":[{"action":"select","track":1}]}"#,&song.project,false).unwrap();
        assert!(tx.send(Ok(Output::Reply(p))).is_ok());
        song.tick(false, true);
        assert_eq!(
            song.producer.take_commands().len(),
            usize::from(permission == Permission::AutoEdit)
        );
        assert_eq!(
            song.producer.pending.is_some(),
            permission == Permission::Review
        );
        let saved = serde_json::to_vec(&song.producer.archive().unwrap()).unwrap();
        let mut restored = Producer::default();
        restored
            .load_threads(serde_json::from_slice(&saved).unwrap())
            .unwrap();
        assert_eq!(restored.producer_notes, "Check the bridge");
        assert!(restored.take_commands().is_empty());
        assert!(restored.fresh().producer_notes.is_empty());
    }
}
