//! Antigravity over the Agent Client Protocol.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

/// Whether the official client recorded a personal Google sign-in as Vibe's active method.
/// The record holds a method name only. Credentials stay in the client's own store, unread.
pub(super) fn saved_personal_login() -> bool {
    env::home_dir().is_some_and(|home| personal_login(&home.join(".gemini/vibe-desktop")))
}
pub(super) fn personal_login(profile: &Path) -> bool {
    let read = |path: &str| -> Option<Value> {
        serde_json::from_slice(&fs::read(profile.join(path)).ok()?).ok()
    };
    // Settings can select an API key or a gateway ahead of the saved sign-in.
    let settings = profile.join("settings.json");
    let personal_settings = match settings.try_exists() {
        Ok(false) => true,
        Ok(true) => read("settings.json").is_some_and(|s| {
            s.is_object()
                && s["modelProvider"].is_null()
                && (s["auth"].is_null()
                    || s["auth"]["type"].is_null()
                    || s["auth"]["type"] == "oauth-personal")
        }),
        Err(_) => false,
    };
    personal_settings
        && read("cache/acp-auth-state.json").is_some_and(|s| s["methodId"] == "oauth-personal")
}

/// The select option for one category, such as `model` or `thought_level`.
fn option<'a>(session: &'a Value, category: &str) -> Option<&'a Value> {
    session["configOptions"].as_array()?.iter().find(|o| {
        o["type"] == "select"
            && o["id"].is_string()
            && (o["category"] == category || o["id"] == category)
    })
}
/// Values of a select option, whose choices may be listed flat or in groups.
fn values(option: &Value) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    for entry in option["options"].as_array().into_iter().flatten() {
        let group = entry["options"].as_array().map(Vec::as_slice);
        for choice in group.unwrap_or(std::slice::from_ref(entry)) {
            if let Some(v) = choice["value"].as_str()
                && !v.is_empty()
                && !found.iter().any(|x| x == v)
            {
                found.push(v.into());
            }
        }
    }
    found
}
fn current_model(session: &Value) -> &str {
    option(session, "model")
        .map_or(&session["models"]["currentModelId"], |o| &o["currentValue"])
        .as_str()
        .unwrap_or_default()
}
fn efforts(session: &Value) -> Vec<String> {
    option(session, "thought_level")
        .map(values)
        .unwrap_or_default()
}
/// Changes one advertised option of this session and requires the client to confirm it.
fn choose(rpc: &mut Rpc, session: &mut Value, id: &str, category: &str, value: &str) -> Result<()> {
    let config = option(session, category)
        .filter(|o| values(o).iter().any(|v| v == value))
        .map(|o| o["id"].clone())
        .context("Selection is no longer offered")?;
    let reply = rpc.call(
        "session/set_config_option",
        json!({"sessionId":id,"configId":config,"value":value}),
    )?;
    session["configOptions"] = reply["configOptions"].clone();
    ensure!(
        option(session, category).is_some_and(|o| o["currentValue"] == value),
        "Antigravity did not confirm the selection"
    );
    Ok(())
}
/// Antigravity reports reasoning choices only for the selected model, so select each in turn.
/// This sends no prompt. It is bounded, and a model that cannot be read just offers no choices.
fn all_efforts(
    rpc: &mut Rpc,
    session: &mut Value,
    id: &str,
    models: &[String],
) -> Vec<(String, Vec<String>)> {
    let initial = current_model(session).to_owned();
    let mut found = vec![(initial.clone(), efforts(session))];
    let deadline = rpc.deadline;
    rpc.deadline = deadline.min(Instant::now() + Duration::from_secs(20));
    for model in models.iter().filter(|m| **m != initial).take(24) {
        if rpc.check().is_err() {
            break;
        }
        if choose(rpc, session, id, "model", model).is_ok() {
            found.push((model.clone(), efforts(session)));
        }
    }
    rpc.deadline = deadline.min(Instant::now() + Duration::from_secs(5));
    if found.len() > 1 {
        // The session is discarded, but do not leave a probe as the client's last choice.
        let _ = choose(rpc, session, id, "model", &initial);
    }
    rpc.deadline = deadline;
    found.retain(|(model, efforts)| models.contains(model) && !efforts.is_empty());
    found
}

/// `interactive` allows `authenticate`, which may open a browser, and only while connecting.
/// Requests and resumes use the saved sign-in, and stop unless `saved` shows it is personal.
pub(super) fn exchange(
    rpc: &mut Rpc,
    r: Option<Request>,
    expected: Option<&Connected>,
    interactive: bool,
    saved: impl Fn() -> bool,
) -> Result<Output> {
    let init = rpc.call(
        "initialize",
        json!({"protocolVersion":1,"clientInfo":client(),"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}}),
    )?;
    ensure!(
        init["authMethods"]
            .as_array()
            .is_some_and(|a| a.iter().any(|m| m["id"] == "oauth-personal")),
        "Update Antigravity to use Google sign-in"
    );
    if interactive && r.is_none() {
        rpc.stage("Finish signing in in your browser if it opens");
        rpc.call("authenticate", json!({"methodId":"oauth-personal"}))?;
    }
    rpc.stage("Checking sign-in");
    // Checked after connecting too, so a client that keeps no record fails here, not on send.
    ensure!(
        saved(),
        SignInRequired(
            "Cannot confirm a personal Google sign-in. Update Antigravity and reconnect."
        )
    );
    rpc.stage("Opening session");
    let offer = r
        .as_ref()
        .map(|r| Offer::new(r, &rpc.options))
        .transpose()?;
    let mut open = json!({"cwd":rpc.dir.path(),"mcpServers":[]});
    if let Some(offer) = &offer {
        open["mcpServers"] = offer.server.acp()?;
        if names_eager_servers(&init) {
            open["_meta"] = json!({"antigravity":{"eagerMcpServers":[tools::NAME]}});
        }
    }
    let mut session = rpc.call("session/new", open)?;
    let id = session["sessionId"]
        .as_str()
        .context("Missing Antigravity session ID")?
        .to_owned();
    let supports = init["agentCapabilities"]["promptCapabilities"]["audio"] == true;
    let current = current_model(&session).to_owned();
    let (Some(r), Some(offer)) = (r, offer) else {
        rpc.stage("Checking available models");
        // Without a model option the client cannot switch, so offer only what is active.
        let mut models = option(&session, "model")
            .map(values)
            .unwrap_or_else(|| vec![current.clone()]);
        models.retain(|m| m.starts_with("gemini-"));
        let model = models
            .iter()
            .find(|m| **m == current)
            .or(models.first())
            .context("Choose a Gemini model in Antigravity and reconnect")?
            .clone();
        let efforts = all_efforts(rpc, &mut session, &id, &models);
        rpc.check()?;
        return Ok(Output::Connected(Connected {
            model,
            effort: None,
            efforts,
            audio: supports,
            models: models.into_iter().map(|m| (m, supports)).collect(),
            identity: "Google · Antigravity CLI".into(),
        }));
    };
    ensure!(
        !r.audio || supports,
        "Antigravity does not advertise audio. Uncheck Mix and try again."
    );
    let model = expected.map_or(current.as_str(), |c| c.model.as_str());
    ensure!(
        model.starts_with("gemini-"),
        "Choose a Gemini model in Antigravity and reconnect"
    );
    if model != current {
        rpc.stage("Selecting model");
        choose(rpc, &mut session, &id, "model", model)
            .context("The active Gemini model changed. Reconnect before sending your project.")?;
    }
    if let Some(effort) = expected.and_then(|c| c.effort.as_deref()) {
        rpc.stage("Applying reasoning level");
        choose(rpc, &mut session, &id, "thought_level", effort)
            .context("Selected reasoning effort is unavailable. Reconnect to refresh the list.")?;
        ensure!(
            current_model(&session) == model,
            "The active Gemini model changed. Reconnect before sending your project."
        );
    }
    let (mut prepared, audio) = rpc.prepare(&r)?;
    rpc.options.web = false;
    prepared.configure(&rpc.options, supports)?;
    let mut prompt = vec![json!({"type":"text","text":prepared.combined()})];
    if let Some(wav) = audio {
        prompt.push(json!({"type":"audio","mimeType":"audio/wav","data":STANDARD.encode(wav)}));
    }
    rpc.agent(&r, &prepared, supports, offer, move |rpc| {
        let result = rpc.call("session/prompt", json!({"sessionId":id,"prompt":prompt}))?;
        ensure!(
            result["stopReason"] == "end_turn",
            "Antigravity stopped before completing the turn"
        );
        Ok(())
    })
}
/// From 1.5.26 the client can show a server's tools to the model directly.
fn names_eager_servers(init: &Value) -> bool {
    let version = init["agentInfo"]["version"].as_str().unwrap_or_default();
    let digits = version.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = digits.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    (next(), next(), next()) >= (1, 5, 26)
}
