use super::*;
#[test]
fn progress_shows_only_assistant_text_and_labels() {
    use super::progress::{Stream, visible};
    assert_eq!(
        visible(r#"{"message":"Warm \"pad\" add"#).unwrap(),
        "Warm \"pad\" add"
    );
    assert_eq!(visible(r#"{"message":"Up \ud83d\ude"#).unwrap(), "Up");
    assert_eq!(
        visible("Listening.\n```json\n{\"edits\":[").unwrap(),
        "Listening."
    );
    assert!(visible(r#"{"edits":[{"op":"tempo""#).is_none());
    let (job, _tx) = Job::fixture();
    let mut s = Stream::default();
    let mut notify = |method: &str, params: &Value| {
        if let Some(event) = s.update(method, params) {
            lock(&job.shared.progress).event(event);
        }
    };
    let started = |kind: &str| json!({"item":{"type":kind,"id":"x","command":"secret"}});
    notify("item/started", &started("commandExecution"));
    assert_eq!(job.progress(), "Working…");
    let count = job.activity().events;
    notify("item/started", &started("reasoning"));
    assert_eq!(job.progress(), "Thinking…");
    let private = json!({"delta":"private","itemId":"x"});
    notify("item/reasoning/textDelta", &private);
    let thought = json!({"update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"private"}}});
    notify("session/update", &thought);
    notify("item/started", &started("userMessage"));
    notify("account/updated", &private);
    assert_eq!(job.progress(), "Thinking…");
    // The three activity signals count. Their payload, background events
    // and echoes of the user's own message never reach the display.
    assert_eq!(job.activity().events, count + 3);
    assert_eq!(job.activity().output_chars, 0);
    let delta = |id: &str, text: &str| json!({"itemId":id,"delta":text});
    let method = "item/agentMessage/delta";
    notify(method, &delta("a", "Hello "));
    assert_eq!(job.progress(), "Hello");
    notify(method, &delta("a", "there"));
    notify("item/started", &started("reasoning"));
    assert_eq!(job.progress(), "Hello there");
    notify(method, &delta("b", "Next"));
    assert_eq!(job.progress(), "Next");
    notify(method, &delta("c", &"é".repeat(100_000)));
    let long = job.progress();
    assert_eq!(long.chars().count(), 4000);
    notify(method, &delta("c", "more"));
    assert_eq!(job.progress(), long);
    assert_eq!(job.activity().output_chars, 11 + 4 + 100_000 + 4);
}
#[test]
fn milestones_record_only_distinct_recent_stages() {
    let (job, _tx) = Job::fixture();
    assert_eq!(job.milestones(), [("Connecting", Duration::ZERO)]);
    {
        let mut status = lock(&job.shared.progress);
        for stage in [
            "Checking sign-in",
            "Checking available models",
            "Preparing your project",
            "Opening session",
            "Sending request",
        ] {
            status.stage(stage);
        }
        status.sent();
        status.event(progress::Event::Stage("Waiting for a reply"));
        status.event(progress::Event::Thinking);
        status.event(progress::Event::Stage("Working"));
        status.event(progress::Event::Thinking);
        status.event(progress::Event::Stage("Receiving reply"));
        status.event(progress::Event::Stage("Receiving reply"));
        status.stage("Checking response");
    }
    let stages = job.milestones();
    assert_eq!(
        stages.iter().map(|(stage, _)| *stage).collect::<Vec<_>>(),
        [
            "Checking available models",
            "Preparing your project",
            "Opening session",
            "Sending request",
            "Waiting for a reply",
            "Thinking",
            "Receiving reply",
            "Checking response"
        ]
    );
    assert!(stages.windows(2).all(|pair| pair[0].1 <= pair[1].1));
}
#[test]
fn both_clients_report_edits_without_exposing_json_or_counting_replays() {
    for codex in [true, false] {
        let (job, _tx) = Job::fixture();
        let mut s = progress::Stream::default();
        let mut send = |text: &str| {
            let event = if codex {
                s.update(
                    "item/agentMessage/delta",
                    &json!({"itemId":"a","delta":text}),
                )
            } else {
                s.update("session/update", &json!({"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}))
            };
            lock(&job.shared.progress).event(event.unwrap());
        };
        assert_eq!(job.activity().stage, "Connecting");
        let first = r#"{"message":"Café","edi"#;
        let second = r#"ts": [{"op":"tempo","#;
        let last = r#""bpm":110}]}"#;
        send(first);
        assert_eq!(job.activity().stage, "Receiving reply");
        send(second);
        assert_eq!(job.activity().stage, "Receiving edits");
        let start = Instant::now();
        send(last);
        assert!(job.activity().idle <= start.elapsed());
        assert_eq!(job.activity().events, 3);
        let answer = [first, second, last].concat();
        if codex {
            let item = json!({"item":{"type":"agentMessage","id":"a","text":answer}});
            let replay = s.update("item/completed", &item).unwrap();
            lock(&job.shared.progress).event(replay);
        }
        lock(&job.shared.progress).sent();
        assert_eq!(job.activity().stage, "Drafting a tempo change");
        assert_eq!(job.activity().output_chars, answer.chars().count());
        assert_eq!(job.progress(), "Café");
    }
}
#[test]
fn only_complete_recognized_edits_generate_musical_milestones() {
    let stages = |chunks: &[&str]| {
        let mut stream = progress::Stream::default();
        let mut status = progress::Status::default();
        for delta in chunks {
            let params = json!({"itemId":"x","delta":delta});
            status.event(stream.update("item/agentMessage/delta", &params).unwrap());
        }
        status
            .milestones()
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| s.starts_with("Drafting"))
            .collect::<Vec<_>>()
    };
    let intro = r#"{"message":"[\"edits\", {\"op\":\"mix\"}]","edits":["#;
    let track = r#"{"op":"track","name":"A } \\ \" [ {","sound":"lead"}"#;
    let clip = r#"{"op":"clip","track":1,"name":"A","start":0,"length":4,"notes":[{"pitch":72,"start":0,"duration":1,"velocity":0.8}]}"#;
    let all = format!("{intro}{track}, {clip}]}}");
    let expected = ["Drafting a track", "Drafting a MIDI clip"];
    assert_eq!(stages(&[&all]), expected);
    let pieces: Vec<_> = (0..all.len()).map(|i| &all[i..i + 1]).collect();
    assert_eq!(stages(&pieces), expected);
    for bad in [
        r#"{"op":"track","name":"A","sound":"lead""#,
        r#"{"op":"mix","track":0,"untrusted":true}"#,
        r#"{"op":"tool","command":"secret"}"#,
        r#"{"op":"tempo","bpm":"fast"}"#,
        r#"{"op":"sample","track":0,"url":"https://untrusted.invalid"}"#,
    ] {
        assert!(stages(&[intro, bad]).is_empty());
    }
    assert!(stages(&[r#"{"other":["#, track]).is_empty());
    assert!(stages(&[r#"{"message":"[\"edits\"]","edits":[]}"#]).is_empty());
}
#[test]
fn long_turns_outlive_setup_but_still_cancel_and_release_the_mix() -> Result<()> {
    let mut rpc = fixture("stall")?;
    let path = rpc.dir.path().to_owned();
    assert!(!can_reclaim(&path));
    rpc.deadline = Instant::now();
    assert!(rpc.check().is_err(), "setup must still time out");
    rpc.deadline = Instant::now() + Duration::from_secs(10);
    rpc.send(json!({"method":"stall"}))?;
    rpc.send(json!({"method":"turn/start","params":{}}))?;
    while !rpc.shared.submitted.load(SeqCst) {
        rpc.check()?;
        thread::sleep(Duration::from_millis(5));
    }
    rpc.deadline = Instant::now() - Duration::from_secs(5 * 60);
    rpc.check()?;
    rpc.shared.cancel.store(true, SeqCst);
    assert!(rpc.receive().is_err());
    drop(rpc);
    assert!(!path.exists());
    Ok(())
}

#[test]
fn dropping_a_stalled_job_returns_at_once_and_reaps_its_process() {
    let job = Job::spawn(|shared| {
        fixture_with("stall", shared)?.call("stall", Value::Null)?;
        bail!("The fixture never answers")
    });
    let shared = job.shared.clone();
    let wait = |running: bool| {
        let start = Instant::now();
        while lock(&shared.process).is_some() != running {
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(true);
    let start = Instant::now();
    drop(job);
    assert!(start.elapsed() < Duration::from_secs(1));
    wait(false);
}
#[test]
fn everything_claude_sends_counts_as_an_update() {
    use super::progress::Stream;
    let (job, _tx) = Job::fixture();
    let mut s = Stream::default();
    let mut count = 0;
    let mut say = |line: Value| {
        lock(&job.shared.progress).event(s.claude(&line).expect("an update"));
        count += 1;
        assert_eq!(job.activity().events, count);
        assert!(job.activity().idle < Duration::from_secs(1));
        (job.activity().stage, job.progress())
    };
    let start = |kind: &str| json!({"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":kind}}});
    let delta = |delta: Value| json!({"type":"stream_event","event":{"type":"content_block_delta","delta":delta}});
    let words = |text: &str| delta(json!({"type":"text_delta","text":text}));
    say(json!({"type":"system","subtype":"init"}));
    say(start("thinking"));
    let private = say(delta(json!({"type":"thinking_delta","thinking":"private"})));
    assert_eq!(private, ("Thinking", "Thinking…".into()));
    say(start("text"));
    say(words("Checking "));
    assert_eq!(say(words("the drums")).1, "Checking the drums");
    // The whole message follows its pieces. It is not written twice.
    let whole = json!({"type":"assistant","message":{"content":[{"type":"text","text":"Checking the drums"}]}});
    assert_eq!(say(whole).1, "Checking the drums");
    assert_eq!(job.activity().output_chars, 18);
    assert_eq!(say(start("tool_use")).0, "Working");
    say(json!({"type":"user","message":{"content":[{"type":"tool_result"}]}}));
    say(start("text"));
    assert_eq!(say(words("Done")).1, "Done");
}
