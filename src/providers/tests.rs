//! Tests provider protocol handling and session behavior.

use super::*;
use crate::model::Project;
use base64::{Engine, engine::general_purpose::STANDARD};

// Launch this same test binary as a scripted provider. No credentials, browser,
// services, user configuration or network are required by the protocol tests.
#[test]
fn scripted_client() {
    let Ok(case) = env::var("VIBE_PROTOCOL_FIXTURE") else {
        return;
    };
    println!();
    let mut authenticated = false;
    let mut logins = 0;
    let mut prompt_id = Value::Null;
    let mut model = if matches!(case.as_str(), "google-model-change" | "google-select") {
        "gemini-different"
    } else {
        "gemini-test"
    }
    .to_string();
    let mut effort = "low".to_string();
    for line in std::io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let params = &msg["params"];
        let id = &msg["id"];
        let answer =
            json!({"message":"Listening test","edits":[{"op":"tempo","bpm":111}]}).to_string();
        let reply = |v: Value| println!("{}", json!({"jsonrpc":"2.0","id":id,"result":v}));
        let notice = |method: &str, params: Value| {
            println!(
                "{}",
                json!({"jsonrpc":"2.0","method":method,"params":params})
            )
        };
        match msg["method"].as_str().unwrap_or_default() {
            "initialize" => reply(
                json!({"authMethods":[{"id":"oauth-personal"}],"agentCapabilities":{"promptCapabilities":{"audio":true}}}),
            ),
            "initialized" => {}
            "account/login/start" => {
                assert_eq!(params["type"], "chatgpt");
                authenticated = case != "login-failure";
                logins += 1;
                reply(json!({"loginId":"a","authUrl":"https://auth.openai.com/example"}));
                notice(
                    "account/login/completed",
                    json!({"success":authenticated,"loginId":"a"}),
                )
            }
            "account/logout" => {
                assert!(msg.get("params").is_none());
                authenticated = false;
                reply(json!({}))
            }
            "account/read" if case.starts_with("login") => reply(if authenticated {
                json!({"account":{"type":"chatgpt","email":format!("artist{logins}@example.org"),"planType":"plus","workspaceName":"Studio"}})
            } else {
                json!({"account":null})
            }),
            "account/read" => {
                reply(json!({"account":{"type":if case=="key"{"apiKey"}else{"chatgpt"}}}))
            }
            "model/list" if params["cursor"] == "next" => reply(
                json!({"data":[{"model":"plain","inputModalities":["text"]}],"nextCursor":null}),
            ),
            "model/list" => reply(json!({"data":[{
                "model":"mock","isDefault":true,"inputModalities":["text","audio"],
                "supportedReasoningEfforts":[
                    {"reasoningEffort":"low","description":""},
                    {"reasoningEffort":"high","description":""}
                ]
            }],"nextCursor":"next"})),
            "thread/start" => {
                assert!(
                    params["developerInstructions"]
                        .as_str()
                        .unwrap()
                        .contains("Listening")
                );
                assert_eq!(params["sandbox"], "read-only");
                assert_eq!(params["ephemeral"], true);
                reply(
                    json!({"thread":{"id":"demo"},"modelProvider":"openai","sandbox":{"type":"readOnly"},"model":if case=="no-audio"{"other"}else{"mock"}}),
                )
            }
            "turn/start" => {
                assert_eq!(
                    params.get("effort"),
                    (case == "effort").then_some(&json!("high"))
                );
                let inputs = params["input"].as_array().unwrap();
                let data: Value =
                    serde_json::from_str(inputs[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(data["musician_request"], "Listen");
                assert_eq!(!data["excerpt"].is_null(), case != "text");
                if case == "text" {
                    assert_eq!(inputs.len(), 1)
                } else {
                    assert_eq!(inputs[1]["type"], "localAudio");
                    let file = fs::read(inputs[1]["path"].as_str().unwrap()).unwrap();
                    assert!(file.starts_with(b"RIFF"));
                }
                reply(json!({"turn":{"id":"demo-turn"}}));
                notice(
                    "item/started",
                    json!({"item":{"type":"reasoning","summary":["private"]}}),
                );
                notice(
                    "item/completed",
                    json!({"item":{"type":"agentMessage","text":answer}}),
                );
                notice(
                    "turn/completed",
                    json!({"turn":{"id":"demo-turn","status":"completed"}}),
                );
            }
            "authenticate" => {
                assert!(case.starts_with("google-connect"), "unexpected sign-in");
                assert_eq!(params["methodId"], "oauth-personal");
                authenticated = true;
                reply(json!({}))
            }
            "session/new" if case == "google-signed-out" => println!(
                "{}",
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"Authentication required"}})
            ),
            "session/new" => {
                assert_eq!(authenticated, case.starts_with("google-connect"));
                assert_eq!(params["mcpServers"], json!([]));
                let mut session = json!({"sessionId":"demo","models":{"currentModelId":model}});
                if matches!(
                    case.as_str(),
                    "google-select" | "google-connect" | "google-resume"
                ) {
                    session["configOptions"] = google_options(&model, &effort);
                }
                reply(session)
            }
            "session/set_config_option" => {
                assert_eq!(params["sessionId"], "demo");
                let value = params["value"].as_str().unwrap().to_string();
                match params["configId"].as_str().unwrap() {
                    "model" => model = value,
                    "thinking" => effort = value,
                    other => panic!("Unexpected option {other}"),
                }
                reply(json!({"configOptions":google_options(&model, &effort)}))
            }
            "stall" => thread::sleep(Duration::from_secs(60)),
            "session/prompt" => {
                prompt_id = id.clone();
                if case == "google-select" {
                    assert_eq!((model.as_str(), effort.as_str()), ("gemini-test", "high"));
                }
                let text = params["prompt"][0]["text"].as_str().unwrap();
                assert!(text.contains("Listening guidance") && text.contains("peak_dbfs"));
                let audio = &params["prompt"][1];
                assert_eq!(audio["type"], "audio");
                assert_eq!(audio["mimeType"], "audio/wav");
                assert!(
                    STANDARD
                        .decode(audio["data"].as_str().unwrap())
                        .unwrap()
                        .starts_with(b"RIFF")
                );
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","method":"session/request_permission","id":42,"params":{}})
                );
                notice(
                    "session/update",
                    json!({"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":answer}}}),
                );
            }
            "" if id == 42 => {
                assert_eq!(msg["result"]["outcome"]["outcome"], "cancelled");
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","id":prompt_id,"result":{"stopReason":"end_turn"}})
                );
            }
            other => panic!("Unexpected method {other}"),
        }
    }
}
fn google_options(model: &str, effort: &str) -> Value {
    let mut options = json!([{
        "id":"model","category":"model","type":"select","currentValue":model,
        "options":[
            {"value":"gemini-different"},
            {"group":"more","options":[
                {"value":"gemini-test"},{"value":"gemini-plain"},{"value":"claude-other"}
            ]}
        ]
    }]);
    if model != "gemini-plain" {
        options.as_array_mut().unwrap().push(json!({
            "id":"thinking","category":"thought_level","type":"select","currentValue":effort,
            "options":[{"value":"low"},{"value":"high"}]
        }));
    }
    options
}
fn fixture(case: &str) -> Result<Rpc> {
    fixture_with(case, Default::default())
}
fn fixture_with(case: &str, shared: Arc<Shared>) -> Result<Rpc> {
    let dir = tempfile::tempdir()?;
    let mut cmd = Command::new(env::current_exe()?);
    cmd.args([
        "--exact",
        "providers::tests::scripted_client",
        "--nocapture",
    ])
    .env("VIBE_PROTOCOL_FIXTURE", case)
    .current_dir(dir.path())
    .stdin(Stdio::piped())
    .stdout(Stdio::piped());
    let mut rpc = Rpc::launch(cmd, dir, shared)?;
    rpc.deadline = Instant::now() + Duration::from_secs(10);
    Ok(rpc)
}
#[test]
fn login_logout_switch_and_reject_wrong_identity() -> Result<()> {
    let mut rpc = fixture("login")?;
    initialize_codex(&mut rpc)?;
    let first = chatgpt(&mut rpc, true, |_| Ok(()))?;
    assert_eq!(first, "artist1@example.org · Studio · plus");
    assert!(matches!(logout(&mut rpc)?, Output::SignedOut));
    assert!(chatgpt(&mut rpc, false, |_| panic!()).is_err());
    let second = chatgpt(&mut rpc, true, |_| Ok(()))?;
    assert_eq!(second, "artist2@example.org · Studio · plus");
    assert!(
        codex(
            &mut rpc,
            None,
            Some(&Connected {
                identity: first,
                model: "mock".into(),
                audio: true,
                ..Default::default()
            }),
            true
        )
        .is_err()
    );
    let mut failed = fixture("login-failure")?;
    assert!(chatgpt(&mut failed, true, |_| Ok(())).is_err());
    Ok(())
}
#[test]
#[cfg(all(windows, target_arch = "x86_64"))]
fn google_switch_command_finds_t3_client_without_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("Artist's Studio $1");
    let base = home.join(".t3/tools/antigravity-acp/win32-x64");
    let exe = base.join("versions/build-123/agy.exe");
    fs::create_dir_all(exe.parent().unwrap())?;
    fs::write(&exe, "")?;
    fs::write(base.join("active.json"), r#"{"releaseId":"build-123"}"#)?;
    let found = t3_client_dir(&home).unwrap().join("agy.exe");
    assert!(found.is_file());
    assert_eq!(
        logout_command(&found),
        Some(format!(
            "& '{}' logout",
            exe.display()
                .to_string()
                .replace('/', "\\")
                .replace('\'', "''")
        ))
    );
    assert!(logout_command(Path::new("bad\npath")).is_none());
    Ok(())
}
#[cfg(unix)]
#[test]
fn desktop_cli_requires_execute_permission_and_quotes_unix_paths() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Artist's studio $HOME");
    fs::write(&path, b"")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    assert!(!executable_file(&path));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    assert!(executable_file(&path));
    assert!(!executable_file(dir.path()));
    assert!(
        logout_command(&path)
            .unwrap()
            .ends_with("Artist'\\''s studio $HOME' logout")
    );
    assert!(logout_command(Path::new("bad\npath")).is_none());
    Ok(())
}
fn request(audio: bool) -> Option<Request> {
    Some(Request {
        project: Project::demo(),
        track: 0,
        clip: Some(0),
        note: None,
        skills: Default::default(),
        beat: 1.,
        audio,
        ask: false,
        prompt: "Listen".into(),
        history: vec![],
    })
}
fn choice(model: &str, effort: Option<&str>) -> Connected {
    Connected {
        model: model.into(),
        effort: effort.map(Into::into),
        audio: true,
        ..Default::default()
    }
}
fn run(case: &str) -> Result<Output> {
    let mut rpc = fixture(case)?;
    let r = request(case != "text");
    let output = if case.starts_with("google") {
        let effort = (case == "google-select").then_some("high");
        let expected = choice("gemini-test", effort);
        google::exchange(&mut rpc, r, Some(&expected), true, || true)
    } else if case == "effort" {
        let expected = Connected {
            identity: "ChatGPT · identity unavailable".into(),
            ..choice("mock", Some("high"))
        };
        codex(&mut rpc, r, Some(&expected), true)
    } else {
        codex(&mut rpc, r, None, true)
    }?;
    // Both harnesses show the message inside the reply, never its JSON or the reasoning.
    let status = lock(&rpc.shared.progress);
    assert_eq!(status.display().1.as_deref(), Some("Listening test"));
    let activity = status.activity();
    assert_eq!(activity.stage, "Checking response");
    assert!(activity.events >= 4 && activity.output_chars > 0);
    Ok(output)
}
#[test]
fn rejects_changed_google_model_before_prompting() {
    let err = run("google-model-change")
        .err()
        .expect("model switch must stop before prompt");
    assert!(err.to_string().contains("model changed"), "{err}");
}
#[test]
fn both_harnesses_deliver_editable_audio_and_text_proposals() -> Result<()> {
    for case in ["google", "google-select", "codex", "effort", "text"] {
        let Output::Reply(p) = run(case)? else {
            bail!("Missing reply")
        };
        assert_eq!(p.project.bpm, 111.);
        assert_eq!(p.changes.len(), 1);
    }
    Ok(())
}
#[test]
fn rejects_key_accounts_and_unadvertised_audio() {
    assert!(run("key").err().unwrap().to_string().contains("ChatGPT"));
    assert!(
        run("no-audio")
            .err()
            .unwrap()
            .to_string()
            .contains("no audio")
    );
}
fn connected(output: Output) -> Connected {
    match output {
        Output::Connected(c) => c,
        _ => panic!("Expected a connection"),
    }
}
#[test]
fn codex_reports_every_page_of_models_and_rejects_stale_choices() -> Result<()> {
    let mut c = connected(codex(&mut fixture("codex")?, None, None, false)?);
    assert_eq!(
        c.models,
        [("mock".to_string(), true), ("plain".to_string(), false)]
    );
    assert_eq!(c.available_efforts(), ["low", "high"]);
    assert!(c.effort.is_none());
    c.effort = Some("high".into());
    assert!(c.select_model("mock") && c.effort.is_some());
    assert!(!c.select_model("missing") && c.model == "mock");
    assert!(c.select_model("plain") && c.effort.is_none() && !c.audio);
    assert!(c.available_efforts().is_empty());
    for (model, effort, reason) in [
        ("mock", Some("extreme"), "effort is unavailable"),
        ("plain", Some("high"), "effort is unavailable"),
        ("retired", None, "model is unavailable"),
    ] {
        let stale = Connected {
            identity: c.identity.clone(),
            efforts: vec![(model.into(), vec!["extreme".into(), "high".into()])],
            ..choice(model, effort)
        };
        let err = codex(&mut fixture("codex")?, request(false), Some(&stale), true)
            .err()
            .unwrap();
        assert!(err.to_string().contains(reason), "{err}");
    }
    Ok(())
}
#[test]
fn google_lists_gemini_models_with_their_own_efforts() -> Result<()> {
    for (case, interactive) in [("google-connect", true), ("google-resume", false)] {
        let c = connected(google::exchange(
            &mut fixture(case)?,
            None,
            None,
            interactive,
            || true,
        )?);
        assert_eq!(c.model, "gemini-test");
        let ids: Vec<_> = c.models.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["gemini-different", "gemini-test", "gemini-plain"]);
        assert_eq!(c.available_efforts(), ["low", "high"]);
        assert!(c.efforts.iter().all(|(id, _)| id != "gemini-plain"));
    }
    Ok(())
}
#[test]
fn resume_reports_signed_out_without_starting_a_login() -> Result<()> {
    // The scripted client panics on `authenticate` here, and `account/login/start` would
    // sign the "login" case in.
    let signed_out = |r: Result<Output>| matches!(resumed(r), Ok(Output::SignedOut));
    assert!(signed_out(codex(&mut fixture("login")?, None, None, false)));
    assert!(signed_out(codex(&mut fixture("key")?, None, None, false)));
    let google =
        |case: &str, r, saved| google::exchange(&mut fixture(case)?, r, None, false, move || saved);
    assert!(signed_out(google("google-signed-out", None, true)));
    assert!(signed_out(google("google-resume", None, false)));
    assert!(google("google", request(false), false).is_err());
    assert!(resumed(Err(anyhow::anyhow!("Provider timed out"))).is_err());
    Ok(())
}
#[test]
fn google_resume_requires_a_recorded_personal_login() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (state, settings) = (
        dir.path().join("cache/acp-auth-state.json"),
        dir.path().join("settings.json"),
    );
    fs::create_dir_all(state.parent().unwrap())?;
    assert!(!google::personal_login(dir.path()));
    fs::write(&state, r#"{"methodId":"gemini-api-key"}"#)?;
    assert!(!google::personal_login(dir.path()));
    fs::write(&state, r#"{"methodId":"oauth-personal"}"#)?;
    assert!(google::personal_login(dir.path()));
    for (text, allowed) in [
        (r#"{"auth":{"type":"oauth-personal"}}"#, true),
        (r#"{"theme":"dark"}"#, true),
        (r#"{"auth":{"type":"gemini-api-key"}}"#, false),
        (r#"{"modelProvider":"gateway"}"#, false),
        ("not json", false),
    ] {
        fs::write(&settings, text)?;
        assert_eq!(google::personal_login(dir.path()), allowed, "{text}");
    }
    Ok(())
}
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
