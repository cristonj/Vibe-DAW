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
                assert_eq!(params["config"]["mcp_servers.files.enabled"], false);
                tools = params["config"]["mcp_servers.vibe"].clone();
                assert_eq!(tools["default_tools_approval_mode"], "approve");
                reply(
                    json!({"thread":{"id":"demo"},"modelProvider":"openai","sandbox":{"type":"readOnly"},"model":if case=="no-audio"{"other"}else{"mock"}}),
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
fn with_tools(case: &str, rpc: &mut Rpc) -> Result<Output> {
    rpc.options.listen = true;
    if case.starts_with("google") {
        google::exchange(rpc, request(false), None, true, || true)
    } else {
        codex(rpc, request(false), None, true)
    }
}
#[test]
fn both_clients_edit_and_listen_through_vibes_tools() -> Result<()> {
    for case in ["tools-listen", "google-tools-listen", "tools-json"] {
        let mut rpc = fixture(case)?;
        let Output::Reply(p) = with_tools(case, &mut rpc)? else {
            panic!()
        };
        assert_eq!(p.project.bpm, Project::demo().bpm);
        assert_eq!(p.message, "Done", "{case}");
        assert_eq!(p.actions.len(), 1);
        assert_eq!(p.notes.as_deref(), Some("Check verse"));
        assert_eq!(p.changes.len(), 1);
        let log = rpc.shared.log.snapshot(false);
        assert!(log.iter().any(|r| r.label == "Reading the verse"), "{case}");
    }
    let mut rpc = fixture("tools-malformed")?;
    let error = with_tools("tools-malformed", &mut rpc).err().unwrap();
    assert!(error.to_string().contains("invalid proposal"), "{error}");
    Ok(())
}
#[test]
fn stopping_a_request_ends_its_tools() -> Result<()> {
    let mut rpc = fixture("tools-stall")?;
    let shared = rpc.shared.clone();
    let worker = thread::spawn(move || with_tools("tools-stall", &mut rpc));
    let end = Instant::now() + Duration::from_secs(10);
    while shared.log.snapshot(false).is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10))
    }
    assert!(!shared.log.snapshot(false).is_empty());
    shared.cancel.store(true, SeqCst);
    let error = worker.join().unwrap().err().unwrap();
    assert!(error.to_string().contains("Cancelled"), "{error}");
    Ok(())
}
