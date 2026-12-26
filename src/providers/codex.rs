use super::*;
pub(super) fn client() -> Value {
    json!({"name":"vibe_desktop","title":"Vibe","version":env!("CARGO_PKG_VERSION")})
}
pub(super) fn identity(account: &Value) -> Result<String> {
    let a = &account["account"];
    ensure!(a["type"] == "chatgpt", "Sign in with a ChatGPT account");
    let labels = ["email", "workspaceName", "planType"]
        .into_iter()
        .filter_map(|k| a[k].as_str())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    Ok(if labels.is_empty() {
        "ChatGPT · identity unavailable".into()
    } else {
        labels.join(" · ")
    })
}
pub(super) fn logout(rpc: &mut Rpc) -> Result<Output> {
    rpc.call("account/logout", Value::Null)?;
    Ok(Output::SignedOut)
}
pub(super) fn chatgpt(
    rpc: &mut Rpc,
    connect: bool,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<String> {
    rpc.stage("Checking sign-in");
    let read = |rpc: &mut Rpc| rpc.call("account/read", json!({"refreshToken":false}));
    let account = read(rpc)?;
    if account["account"]["type"] == "chatgpt" {
        return identity(&account);
    }
    ensure!(
        account["account"].is_null(),
        SignInRequired(
            "The Codex CLI is using a different login. Sign in with ChatGPT in Codex first."
        )
    );
    ensure!(connect, SignInRequired("Reconnect to sign in with ChatGPT"));
    let login = rpc.call("account/login/start", json!({"type":"chatgpt"}))?;
    let url = login["authUrl"]
        .as_str()
        .context("Missing ChatGPT login link")?;
    ensure!(
        url.starts_with("https://auth.openai.com/") || url.starts_with("https://chatgpt.com/"),
        "Unrecognized ChatGPT login host"
    );
    rpc.stage("Finish signing in in your browser");
    open(url)?;
    loop {
        let m = rpc.receive()?;
        if m["method"] == "account/login/completed" && m["params"]["loginId"] == login["loginId"] {
            ensure!(
                m["params"]["success"] == true,
                "ChatGPT sign-in was not completed"
            );
            return identity(&read(rpc)?);
        }
    }
}
pub(super) fn audio_model(rows: &[Value], id: &str) -> bool {
    rows.iter().any(|m| {
        m["model"] == id
            && m["inputModalities"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == "audio"))
    })
}
pub(super) fn codex_models(rpc: &mut Rpc) -> Result<Vec<Value>> {
    rpc.stage("Checking available models");
    let mut rows = vec![];
    let mut params = json!({"modelProvider":"openai"});
    for _ in 0..10 {
        let page = rpc.call("model/list", params.clone())?;
        let data = page["data"]
            .as_array()
            .context("Missing Codex model catalog")?;
        rows.extend(data.iter().cloned());
        match page["nextCursor"].as_str() {
            Some(cursor) if !cursor.is_empty() => params["cursor"] = cursor.into(),
            _ => break,
        }
    }
    Ok(rows)
}
pub(super) fn codex_efforts(rows: &[Value]) -> Vec<(String, Vec<String>)> {
    rows.iter()
        .filter_map(|m| {
            let efforts: Vec<String> = m["supportedReasoningEfforts"]
                .as_array()?
                .iter()
                .filter_map(|e| e["reasoningEffort"].as_str())
                .filter(|e| !e.is_empty())
                .map(Into::into)
                .collect();
            (!efforts.is_empty()).then_some((m["model"].as_str()?.into(), efforts))
        })
        .collect()
}
pub(super) fn initialize_codex(rpc: &mut Rpc) -> Result<()> {
    rpc.call(
        "initialize",
        json!({"clientInfo":client(),"capabilities":null}),
    )?;
    rpc.send(json!({"jsonrpc":"2.0","method":"initialized"}))?;
    Ok(())
}
/// `interactive` allows a browser sign-in. Only connecting does that: a message never signs in.
pub(super) fn connect(rpc: &mut Rpc, interactive: bool) -> Result<Connected> {
    initialize_codex(rpc)?;
    let identity = chatgpt(rpc, interactive, |url| {
        webbrowser::open(url)?;
        Ok(())
    })?;
    let rows = codex_models(rpc)?;
    let model = default_model(&rows)?;
    Ok(Connected {
        model: model.into(),
        models: rows
            .iter()
            .filter_map(|m| m["model"].as_str())
            .map(|id| (id.into(), audio_model(&rows, id)))
            .collect(),
        efforts: codex_efforts(&rows),
        effort: None,
        audio: audio_model(&rows, model),
        identity,
    })
}
fn default_model(rows: &[Value]) -> Result<&str> {
    rows.iter()
        .find(|m| m["isDefault"] == true)
        .or(rows.first())
        .and_then(|m| m["model"].as_str())
        .context("No available Codex model")
}
pub(super) fn open(mut rpc: Rpc, web: bool) -> Result<Session> {
    initialize_codex(&mut rpc)?;
    chatgpt(&mut rpc, false, |_| Ok(()))?;
    let rows = codex_models(&mut rpc)?;
    rpc.stage("Opening session");
    let server = tools::Server::open()?;
    let mut config = server.codex(&coding_servers(&mut rpc)?)?;
    config["features.multi_agent_v2"] = json!(true);
    config["agents.max_depth"] = json!(1);
    config["agents.max_threads"] = json!(4);
    config["web_search"] = json!(if web { "live" } else { "disabled" });
    // Cue works through Vibe's tools alone. Codex's own, with its instructions for programming,
    // would more than double what it reads before every step.
    for part in [
        "permissions_instructions",
        "apps_instructions",
        "collaboration_mode_instructions",
        "environment_context",
    ] {
        config[format!("include_{part}")] = json!(false);
    }
    for tool in [
        "apps",
        "browser_use",
        "computer_use",
        "goals",
        "hooks",
        "image_generation",
        "memories",
        "plugins",
        "shell_tool",
        "tool_suggest",
        "unified_exec",
    ] {
        config[format!("features.{tool}")] = json!(false);
    }
    config["skills.include_instructions"] = json!(false);
    config["skills.bundled.enabled"] = json!(false);
    let thread = rpc.call(
        "thread/start",
        json!({
            "model":default_model(&rows)?,"modelProvider":"openai","sandbox":"read-only","approvalPolicy":"never",
            "config":config,"ephemeral":true,"cwd":rpc.dir.path(),"baseInstructions":*crate::producer::INSTRUCTIONS,
            "developerInstructions":"Rules from AGENTS.md are for programming. They do not apply to music.\nIf the musician asks for subagents, give each one part of the music, have it return edits without calling tools, and apply those yourself."
        }),
    )?;
    ensure!(
        thread["modelProvider"] == "openai" && thread["sandbox"]["type"] == "readOnly",
        "Codex could not start a read-only OpenAI session"
    );
    let id = thread["thread"]["id"]
        .as_str()
        .context("Missing Codex thread ID")?;
    rpc.root_thread = Some(id.to_owned());
    let kind = (Provider::OpenAI, web);
    Ok(Session::new(rpc, kind, id, server, rows.into()))
}
pub(super) fn turn(
    s: &mut Session,
    r: Request,
    expected: Option<&Connected>,
    options: Options,
) -> Result<Output> {
    // The account can change between messages, outside Vibe.
    let identity = chatgpt(&mut s.rpc, false, |_| Ok(()))?;
    ensure!(
        expected.is_none_or(|x| x.identity == identity),
        "ChatGPT account changed. Reconnect before sharing your project."
    );
    let rows = s.catalog.as_array().cloned().unwrap_or_default();
    let model = match expected {
        Some(c) => rows
            .iter()
            .filter_map(|m| m["model"].as_str())
            .find(|m| *m == c.model)
            .context("Selected model is unavailable. Reconnect to refresh the list.")?,
        None => default_model(&rows)?,
    };
    // Check the choice against this catalog, not the one the picker was filled from.
    let current = expected.map(|c| Connected {
        efforts: codex_efforts(&rows),
        ..c.clone()
    });
    let effort = current
        .as_ref()
        .map(Connected::checked_effort)
        .transpose()?;
    let hears = audio_model(&rows, model) && expected.is_none_or(|c| c.audio);
    ensure!(
        hears || !r.audio,
        "Codex model has no audio input. Uncheck Mix and try again."
    );
    let (prompt, audio) = s.message(&r, &options, hears)?;
    let mut input = vec![json!({"type":"text","text":prompt.data.to_string(),"text_elements":[]})];
    if let Some(wav) = audio {
        let path = s.rpc.dir.path().join("mix.wav");
        fs::write(&path, wav)?;
        input.push(json!({"type":"localAudio","path":path}));
    }
    let mut media = vec![];
    for f in &r.attachments {
        use crate::producer::attachments::Kind;
        let (kind, suffix) = match f.kind {
            Kind::Image(mime) => {
                ensure!(
                    rows.iter().any(|row| row["model"] == model
                        && row["inputModalities"]
                            .as_array()
                            .is_some_and(|m| m.iter().any(|x| x == "image"))),
                    "Choose a Codex model with image support or remove the image."
                );
                ("localImage", mime.trim_start_matches("image/"))
            }
            Kind::Audio(_) if hears => ("localAudio", "wav"),
            _ => continue,
        };
        let file = tempfile::Builder::new()
            .suffix(&format!(".{suffix}"))
            .tempfile_in(s.rpc.dir.path())?;
        fs::write(file.path(), &f.bytes)?;
        input.push(json!({"type":kind,"path":file.path()}));
        media.push(file);
    }
    let mut params = json!({"threadId":s.id,"input":input,"model":model});
    if let Some(effort) = effort.flatten() {
        params["effort"] = effort.into();
    }
    let thread = s.id.clone();
    s.run(&r, &prompt, hears, options, move |rpc| {
        let turn = rpc.call("turn/start", params)?["turn"]["id"].take();
        lock(&rpc.shared.steering).begin(&thread, turn.as_str().unwrap_or_default());
        loop {
            let m = rpc.receive()?;
            if m["method"] == "turn/completed" && m["params"]["turn"]["id"] == turn {
                ensure!(
                    m["params"]["turn"]["status"] == "completed",
                    "Codex could not finish. Check your plan and the model's audio support."
                );
                return Ok(());
            }
        }
    })
}
/// Names of the MCP servers in the musician's own Codex setup.
fn coding_servers(rpc: &mut Rpc) -> Result<Vec<String>> {
    // An older client without this method simply has nothing switched off.
    let found = rpc.call("config/read", json!({"includeLayers":false}));
    rpc.check()?;
    Ok(found
        .ok()
        .and_then(|v| {
            Some(
                v["config"]["mcp_servers"]
                    .as_object()?
                    .keys()
                    .cloned()
                    .collect(),
            )
        })
        .unwrap_or_default())
}
