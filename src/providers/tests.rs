//! Tests provider protocol handling and session behavior.

use super::*;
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
    let mut turns = 0;
    let mut tools = Value::Null;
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
        let answer = json!({"message":"Tempo","edits":[{"op":"tempo","bpm":111}]}).to_string();
        if case == "claude" {
            assert_eq!(msg["type"], "user");
            let blocks = msg["message"]["content"].as_array().unwrap();
            assert_eq!(blocks.len(), 2);
            assert!(
                blocks[0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("Analysis only")
            );
            assert_eq!(blocks[1]["type"], "image");

            println!(
                "{}",
                json!({"type":"assistant","message":{"content":[{"type":"text","text":"Checking the tempo"},{"type":"tool_use"}]}})
            );
            println!(
                "{}",
                json!({"type":"result","subtype":"success","is_error":false,"result":answer})
            );
            return;
        }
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
                json!({"authMethods":[{"id":"oauth-personal"}],"agentCapabilities":{"promptCapabilities":{"audio":true,"image":true}}}),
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
                "model":"mock","isDefault":true,"inputModalities":["text","audio","image"],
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
                assert_eq!(params["config"]["mcp_servers.files.enabled"], false);
                tools = params["config"]["mcp_servers.vibe"].clone();
                assert_eq!(tools["default_tools_approval_mode"], "approve");
                reply(
                    json!({"thread":{"id":"demo"},"modelProvider":"openai","sandbox":{"type":"readOnly"},"model":"mock"}),
                )
            }
            "config/read" => reply(json!({"config":{"mcp_servers":{"files":{"command":"files"}}}})),
            "turn/start" | "session/prompt" if case.contains("tools") => {
                let mut vibe = tools::tests::Peer::from_config(&tools);
                let answer = use_tools(&case, &mut vibe);
                if case.starts_with("google") {
                    assert_eq!(params["sessionId"], "demo");
                    for update in [
                        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Reading the verse"}}),
                        json!({"sessionUpdate":"tool_call","title":"Run mcp_vibe_edit"}),
                        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":answer}}),
                    ] {
                        notice("session/update", json!({"update":update}));
                    }
                    reply(json!({"stopReason":"end_turn"}))
                } else {
                    assert_eq!(params["threadId"], "demo");
                    reply(json!({"turn":{"id":"turn"}}));
                    for item in [
                        json!({"type":"agentMessage","phase":"commentary","text":"Reading the verse"}),
                        json!({"type":"agentMessage","text":answer}),
                    ] {
                        notice("item/completed", json!({"item":item}));
                    }
                    notice(
                        "turn/completed",
                        json!({"turn":{"id":"turn","status":"completed"}}),
                    )
                }
            }
            // Only a session's first message brings the song and the chat so far.
            "turn/start" if case == "follow" => {
                let text = params["input"][0]["text"].as_str().unwrap();
                let data: Value = serde_json::from_str(text).unwrap();
                turns += 1;
                assert_eq!(data["session"].is_null(), turns > 1);
                assert_eq!(data["session_changes"].is_null(), turns == 1);
                reply(json!({"turn":{"id":"turn"}}));
                let text = turns.to_string();
                notice(
                    "item/completed",
                    json!({"item":{"type":"agentMessage","text":text}}),
                );
                notice(
                    "turn/completed",
                    json!({"turn":{"id":"turn","status":"completed"}}),
                );
            }
            "turn/start" if case == "steer" => reply(json!({"turn":{"id":"turn"}})),
            "turn/steer" => {
                assert_eq!(params["expectedTurnId"], "turn");
                let text = params["input"][0]["text"].as_str().unwrap();
                let data: Value = serde_json::from_str(text).unwrap();
                let text = data["musician_request"].as_str().unwrap();
                assert_eq!(data["selection"]["range_beats"]["start"], 8.);
                if text == "Late" {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600}})
                    );
                    notice(
                        "turn/completed",
                        json!({"turn":{"id":"turn","status":"completed"}}),
                    );
                } else {
                    reply(json!({"turnId":"turn"}));
                    notice(
                        "item/completed",
                        json!({"item":{"type":"agentMessage","text":text}}),
                    );
                    notice(
                        "item/completed",
                        json!({"threadId":"child","item":{"type":"agentMessage","text":"Child output"}}),
                    );
                }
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
                if case == "codex" {
                    assert_eq!(data["attachments"][0]["text"], "verse");
                    assert_eq!(inputs[2]["type"], "localImage");
                    assert!(
                        fs::read(inputs[2]["path"].as_str().unwrap())
                            .unwrap()
                            .starts_with(b"\x89PNG")
                    );
                    assert_eq!(inputs[3]["type"], "localAudio");
                }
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
                tools = params["mcpServers"][0].clone();
                // Checking a sign-in starts no servers.
                assert_eq!(
                    tools.is_null(),
                    case.contains("connect") || case.contains("resume")
                );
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
            "session/prompt" if case == "google-steer" => {
                assert_eq!(params["sessionId"], "demo");
                if prompt_id.is_null() {
                    prompt_id = id.clone();
                    let mut vibe = tools::tests::Peer::from_config(&tools);
                    let r = vibe.tool("edit", json!({"edits":[{"op":"tempo","bpm":104}]}));
                    assert_eq!(r["isError"], false);
                    notice(
                        "session/update",
                        json!({"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Unfinished"}}}),
                    );
                } else {
                    let inputs = params["prompt"].as_array().unwrap();
                    assert_eq!(inputs.len(), 1);
                    let text = inputs[0]["text"].as_str().unwrap();
                    let data: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
                    assert_eq!(data[0]["musician_request"], "Brighter");
                    assert_eq!(data[0]["selection"]["range_beats"]["start"], 8.);
                    assert_eq!(data[1]["musician_request"], "Only the chorus");
                    notice(
                        "session/update",
                        json!({"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Adjusted"}}}),
                    );
                    reply(json!({"stopReason":"end_turn"}));
                }
            }
            "session/cancel" if case == "google-steer" => {
                assert!(id.is_null());
                assert_eq!(params["sessionId"], "demo");
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","id":prompt_id,"result":{"stopReason":"cancelled"}})
                );
            }
            "session/prompt" => {
                prompt_id = id.clone();
                if case == "google-select" {
                    assert_eq!((model.as_str(), effort.as_str()), ("gemini-test", "high"));
                }
                let text = params["prompt"][0]["text"].as_str().unwrap();
                assert!(text.contains(r#""title":"Listening""#) && text.contains("peak_dbfs"));
                if case == "google" {
                    assert!(text.contains("verse.txt"));
                    assert_eq!(params["prompt"][2]["mimeType"], "image/png");
                    assert_eq!(params["prompt"][3]["mimeType"], "audio/wav");
                }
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
    Ok(())
}
#[cfg(unix)]
#[test]
fn desktop_cli_requires_execute_permission() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Artist's studio $HOME");
    fs::write(&path, b"")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    assert!(!executable_file(&path));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    assert!(executable_file(&path));
    assert!(!executable_file(dir.path()));
    Ok(())
}
fn request(audio: bool) -> Request {
    Request {
        attachments: vec![],
        focus: Default::default(),
        project: Project::demo(),
        track: 0,
        clip: Some(0),
        note: None,
        skills: Default::default(),
        beat: 1.,
        screen: String::new(),
        audio,
        ask: false,
        prompt: "Listen".into(),
        history: vec![],
        conversation: Some((7, 0)),
    }
}
fn choice(model: &str, effort: Option<&str>) -> Connected {
    let gemini = model.starts_with("gemini");
    let identity = if gemini {
        ""
    } else {
        "ChatGPT · identity unavailable"
    };
    Connected {
        identity: identity.into(),
        model: model.into(),
        effort: effort.map(Into::into),
        audio: true,
        ..Default::default()
    }
}
/// Opens a scripted client the way a message does.
fn session(case: &str) -> Result<Session> {
    let rpc = fixture(case)?;
    if case.starts_with("google") {
        google::open(rpc, false, || true)
    } else {
        codex::open(rpc, false)
    }
}
fn turn(
    session: &mut Session,
    r: Request,
    expected: Option<&Connected>,
    options: Options,
) -> Result<Output> {
    match session.catalog["hears"].is_null() {
        true => codex::turn(session, r, expected, options),
        false => google::turn(session, r, expected, options, || true),
    }
}
fn run(case: &str) -> Result<Output> {
    let mut session = session(case)?;
    let expected = match case {
        "google-select" => Some(choice("gemini-test", Some("high"))),
        "effort" => Some(choice("mock", Some("high"))),
        "no-audio" => Some(choice("plain", None)),
        _ if case.starts_with("google") => Some(choice("gemini-test", None)),
        _ => None,
    };
    let mut r = request(case != "text");
    if matches!(case, "codex" | "google") {
        use crate::producer::attachments::File;
        r.attachments = vec![
            File::new("verse.txt".into(), b"verse".to_vec())?,
            File::new(
                "reference.png".into(),
                include_bytes!("../skin/wordmark.png").to_vec(),
            )?,
            File::new(
                "guitar.wav".into(),
                include_bytes!("../producer/sample_catalog/guitar-e3.wav").to_vec(),
            )?,
        ];
    }
    let output = turn(&mut session, r, expected.as_ref(), Options::default())?;
    let rpc = &session.rpc;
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
fn claude_proposes_edits_without_sending_audio() -> Result<()> {
    use crate::producer::attachments::File;
    let mut session = Session::new(
        fixture("claude")?,
        (Provider::Claude, false),
        "",
        tools::Server::open()?,
        Value::Null,
    );
    assert!(
        session
            .turn(request(true), None, Options::default())
            .is_err()
    );
    let mut r = request(false);
    r.attachments = vec![
        File::new(
            "clip.wav".into(),
            include_bytes!("../producer/sample_catalog/guitar-e3.wav").to_vec(),
        )?,
        File::new(
            "score.png".into(),
            include_bytes!("../skin/wordmark.png").to_vec(),
        )?,
    ];
    let Output::Reply(p) = session.turn(
        r,
        None,
        Options {
            listen: true,
            ..Default::default()
        },
    )?
    else {
        bail!("Missing reply")
    };
    assert_eq!(p.project.bpm, 111.);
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
#[test]
fn codex_reports_every_page_of_models_and_rejects_stale_choices() -> Result<()> {
    let mut c = codex::connect(&mut fixture("codex")?, false)?;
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
    // Someone else signed in to the client since the last message.
    c.identity = "someone else".into();
    let changed = codex::turn(
        &mut session("codex")?,
        request(false),
        Some(&c),
        Options::default(),
    );
    assert!(
        changed
            .err()
            .unwrap()
            .to_string()
            .contains("account changed")
    );
    for (model, effort, reason) in [
        ("mock", Some("extreme"), "effort is unavailable"),
        ("plain", Some("high"), "effort is unavailable"),
        ("retired", None, "model is unavailable"),
    ] {
        let stale = Connected {
            efforts: vec![(model.into(), vec!["extreme".into(), "high".into()])],
            ..choice(model, effort)
        };
        let err = turn(
            &mut session("codex")?,
            request(false),
            Some(&stale),
            Options::default(),
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains(reason), "{err}");
    }
    Ok(())
}
#[test]
fn google_lists_gemini_models_with_their_own_efforts() -> Result<()> {
    for (case, interactive) in [("google-connect", true), ("google-resume", false)] {
        let c = google::connect(&mut fixture(case)?, interactive, || true)?;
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
    let signed_out =
        |r: Result<Connected>| matches!(resumed(r.map(Output::Connected)), Ok(Output::SignedOut));
    assert!(signed_out(codex::connect(&mut fixture("login")?, false)));
    assert!(signed_out(codex::connect(&mut fixture("key")?, false)));
    let google = |case: &str, saved| google::connect(&mut fixture(case)?, false, move || saved);
    assert!(signed_out(google("google-signed-out", true)));
    assert!(signed_out(google("google-resume", false)));
    assert!(google::open(fixture("google")?, false, || false).is_err());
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

#[path = "tests/progress.rs"]
mod progress_tests;
/// Plays the client's side of a request: read, edit, correct a mistake, listen, finish.
fn use_tools(case: &str, vibe: &mut tools::tests::Peer) -> String {
    let text = |v: &Value| v["content"][0]["text"].as_str().unwrap().to_string();
    let r = vibe.tool("inspect", json!({"queries":[{"get":"lyrics"}]}));
    assert_eq!(r["isError"], false, "{r}");
    if case.contains("stall") {
        thread::sleep(Duration::from_secs(60))
    }
    if case.contains("malformed") {
        return "{broken".into();
    }
    if case.contains("json") {
        return json!({"message":"Done","notes":"Check verse","edits":[{"op":"cue","text":"Intro","start":0.5,"lyric":false}],"actions":[{"action":"seek","beat":1}]}).to_string();
    }
    let r = vibe.tool(
        "edit",
        json!({"edits":[{"op":"tempo","bpm":100},{"op":"mix","track":99,"pan":0}]}),
    );
    assert_eq!(r["isError"], true);
    assert!(text(&r).contains("edit[1]") && text(&r).contains("Nothing from this batch"));
    let edits = json!([{"op":"cue","text":"Intro","start":0.5,"lyric":false}]);
    // A client may also send the array as a string.
    let r = vibe.tool("edit", json!({"edits":edits.to_string()}));
    assert_eq!(r["isError"], false, "{r}");
    if case.contains("listen") {
        let r = vibe.tool(
            "inspect",
            json!({"queries":[{"get":"listen","from":0,"to":0.1,"stems":false}]}),
        );
        assert_eq!(r["content"][1]["type"], "audio");
    }
    assert_eq!(vibe.tool("shell", json!({}))["isError"], true);
    vibe.tool("note", json!({"text":"Check verse"}));
    vibe.tool("act", json!({"actions":[{"action":"seek","beat":1}]}));
    "Done".into()
}
fn with_tools(session: &mut Session) -> Result<Output> {
    let options = Options {
        listen: true,
        ..Default::default()
    };
    turn(session, request(false), None, options)
}
#[test]
fn both_clients_edit_and_listen_through_vibes_tools() -> Result<()> {
    for case in ["tools-listen", "google-tools-listen", "tools-json"] {
        let mut session = session(case)?;
        let Output::Reply(p) = with_tools(&mut session)? else {
            panic!()
        };
        assert_eq!(p.project.bpm, Project::demo().bpm);
        assert_eq!(p.message, "Done", "{case}");
        assert_eq!(p.actions.len(), 1);
        assert_eq!(p.notes.as_deref(), Some("Check verse"));
        assert_eq!(p.changes.len(), 1);
        let shown = lock(&session.rpc.shared.draft).take();
        assert!(case == "tools-json" || shown.unwrap() == p.project);
        let log = session.rpc.shared.log.snapshot(false);
        assert!(log.iter().any(|r| r.label == "Reading the verse"), "{case}");
    }
    let error = with_tools(&mut session("tools-malformed")?).err().unwrap();
    assert!(error.to_string().contains("invalid proposal"), "{error}");
    Ok(())
}
#[test]
fn stopping_a_request_ends_its_tools() -> Result<()> {
    let mut session = session("tools-stall")?;
    let shared = session.rpc.shared.clone();
    let worker = thread::spawn(move || with_tools(&mut session));
    let end = Instant::now() + Duration::from_secs(10);
    while shared.log.snapshot(false).is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10))
    }
    assert!(!shared.log.snapshot(false).is_empty());
    let stopped = Instant::now();
    shared.cancel.store(true, SeqCst);
    let error = worker.join().unwrap().err().unwrap();
    assert!(error.to_string().contains("Cancelled"), "{error}");
    assert!(stopped.elapsed() < Duration::from_secs(5));
    Ok(())
}
#[test]
fn google_steering_keeps_one_draft_and_replaces_partial_output() -> Result<()> {
    let mut session = session("google-steer")?;
    let shared = session.rpc.shared.clone();
    let worker = thread::spawn(move || with_tools(&mut session));
    let end = Instant::now() + Duration::from_secs(10);
    while lock(&shared.draft).is_none() && Instant::now() < end {
        thread::sleep(Duration::from_millis(5))
    }
    let mut focus = crate::producer::MessageFocus::default();
    focus.focus.range = Some((8., 36.));
    {
        let mut steering = lock(&shared.steering);
        assert!(steering.add("Brighter", focus.clone()));
        assert!(steering.add("Only the chorus", focus));
    }
    let Output::Reply(p) = worker.join().unwrap()? else {
        panic!()
    };
    assert_eq!(p.project.bpm, 104.);
    assert_eq!(p.message, "Adjusted");
    assert!(lock(&shared.steering).close().is_empty());
    Ok(())
}
#[test]
fn a_message_can_join_the_reply_in_progress() -> Result<()> {
    let mut session = session("steer")?;
    let shared = session.rpc.shared.clone();
    let worker = thread::spawn(move || with_tools(&mut session));
    let end = Instant::now() + Duration::from_secs(10);
    while !lock(&shared.steering).open() && Instant::now() < end {
        thread::sleep(Duration::from_millis(5))
    }
    let mut focus = crate::producer::MessageFocus::default();
    focus.focus.range = Some((8., 36.));
    focus.label = "Bars 3–10 · Bass".into();
    assert!(lock(&shared.steering).add("Brighter", focus.clone()));
    assert!(lock(&shared.steering).add("Late", focus));
    let Output::Reply(p) = worker.join().unwrap()? else {
        panic!()
    };
    assert_eq!(p.message, "Brighter");
    assert_eq!(
        lock(&shared.steering).updates(),
        [
            ("Brighter".into(), "Steered", "Bars 3–10 · Bass".into()),
            (
                "Late".into(),
                "Too late for this turn",
                "Bars 3–10 · Bass".into()
            )
        ]
    );
    let left = lock(&shared.steering).close();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].1.focus.range, Some((8., 36.)));
    assert_eq!(left[0].0, "Late");
    assert!(!lock(&shared.steering).add("Later", Default::default()));
    Ok(())
}
#[test]
fn a_kept_session_continues_only_its_own_conversation() -> Result<()> {
    let kind = (Provider::OpenAI, false);
    let mut held = session("follow")?;
    for turns in 0..2 {
        let mut r = request(false);
        r.conversation = Some((7, turns));
        assert!(held.fits(kind, r.conversation));
        // Another thread, or this one from an earlier reply, needs a new session.
        assert_eq!(held.fits(kind, Some((8, turns))), turns == 0);
        assert!(!held.fits((Provider::Google, false), r.conversation));
        let job = Arc::new(Shared::default());
        assert!(held.serve(job.clone()));
        let Output::Reply(p) = turn(&mut held, r, None, Options::default())? else {
            panic!()
        };
        assert_eq!(p.message, (turns + 1).to_string());
        assert!(job.submitted.load(SeqCst));
    }
    Ok(())
}
/// Asks a real model to show something and times it. `VIBE_SMOKE_EXE` is a built
/// Vibe, `VIBE_SMOKE_ASK` the message with `VIBE_SMOKE_MODEL` and `VIBE_SMOKE_EFFORT`.
#[test]
#[ignore = "sends one message with the ChatGPT account on this computer"]
fn live_show() -> Result<()> {
    let wait = |job: &Job| job.result.recv_timeout(Duration::from_secs(60)).unwrap();
    let Output::Connected(mut account) = wait(&Job::resume(Provider::OpenAI))? else {
        bail!("Sign in first")
    };
    if let Ok(model) = env::var("VIBE_SMOKE_MODEL") {
        assert!(account.select_model(&model));
    }
    account.effort = env::var("VIBE_SMOKE_EFFORT").ok();
    let ask = env::var("VIBE_SMOKE_ASK")?;
    let mut request = request(false);
    request.project = Project::demo();
    request.prompt = ask.clone();
    let start = Instant::now();
    let job = Job::start(Provider::OpenAI, Some(request), Some(account));
    let mut shown = vec![];
    let reply = loop {
        if let Some((guide, reply)) = job.board().take_guide() {
            let title = guide.title();
            let asked = guide.asked();
            shown.push(format!(
                "{:.1?} {title} asked {asked} {guide:?}",
                start.elapsed()
            ));
            let _ = reply.send(Ok(format!("Showing {title}.")));
        }
        if let Ok(done) = job.result.recv_timeout(Duration::from_millis(20)) {
            break done?;
        }
        ensure!(start.elapsed() < Duration::from_secs(120), "Too slow");
    };
    println!(
        "ASKED {ask}\nTOOK {:.1?}\nSHOWN {shown:#?}",
        start.elapsed()
    );
    for row in job.rows(true) {
        println!("ROW {}", row.label);
    }
    if let Output::Reply(reply) = reply {
        println!("SAID {}", reply.message);
    }
    Ok(())
}
