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

/// Says hello and, only while connecting, may open a browser to sign in. Everything else uses
/// the saved sign-in, and stops unless `saved` shows it is personal.
fn initialize(rpc: &mut Rpc, interactive: bool, saved: impl Fn() -> bool) -> Result<Value> {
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
    if interactive {
        rpc.stage("Finish signing in in your browser if it opens");
        rpc.call("authenticate", json!({"methodId":"oauth-personal"}))?;
    }
    rpc.stage("Checking sign-in");
    // Checked after connecting too, so a client that keeps no record fails here, not on send.
    check_login(saved)?;
    Ok(init)
}
fn check_login(saved: impl Fn() -> bool) -> Result<()> {
    ensure!(
        saved(),
        SignInRequired(
            "Cannot confirm a personal Google sign-in. Update Antigravity and reconnect."
        )
    );
    Ok(())
}
/// Starts a session. The result also says whether its models can hear.
fn start(rpc: &mut Rpc, init: &Value, mut params: Value) -> Result<(String, Value)> {
    rpc.stage("Opening session");
    params["cwd"] = json!(rpc.dir.path());
    let mut session = rpc.call("session/new", params)?;
    let id = session["sessionId"]
        .as_str()
        .context("Missing Antigravity session ID")?
        .to_owned();
    session["hears"] = json!(init["agentCapabilities"]["promptCapabilities"]["audio"] == true);
    session["images"] = json!(init["agentCapabilities"]["promptCapabilities"]["image"] == true);
    Ok((id, session))
}
pub(super) fn connect(
    rpc: &mut Rpc,
    interactive: bool,
    saved: impl Fn() -> bool,
) -> Result<Connected> {
    let init = initialize(rpc, interactive, saved)?;
    let (id, mut session) = start(rpc, &init, json!({"mcpServers":[]}))?;
    let hears = session["hears"] == true;
    let current = current_model(&session).to_owned();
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
    Ok(Connected {
        model,
        effort: None,
        efforts,
        audio: hears,
        models: models.into_iter().map(|m| (m, hears)).collect(),
        identity: "Google · Antigravity CLI".into(),
    })
}
pub(super) fn open(mut rpc: Rpc, web: bool, saved: impl Fn() -> bool) -> Result<Session> {
    let init = initialize(&mut rpc, false, saved)?;
    let server = tools::Server::open()?;
    let mut params = json!({"mcpServers":server.acp()?});
    if names_eager_servers(&init) {
        params["_meta"] = json!({"antigravity":{"eagerMcpServers":[tools::NAME]}});
    }
    let (id, session) = start(&mut rpc, &init, params)?;
    let kind = (Provider::Google, web);
    let mut session = Session::new(rpc, kind, &id, server, session);
    session.sounds = Some(Default::default());
    Ok(session)
}
pub(super) fn turn(
    s: &mut Session,
    r: Request,
    expected: Option<&Connected>,
    mut options: Options,
    saved: impl Fn() -> bool,
) -> Result<Output> {
    check_login(saved)?;
    let hears = s.catalog["hears"] == true && expected.is_none_or(|c| c.audio);
    ensure!(
        !r.audio || hears,
        "Antigravity does not advertise audio. Uncheck Mix and try again."
    );
    let current = current_model(&s.catalog).to_owned();
    let model = expected.map_or(current.as_str(), |c| c.model.as_str());
    ensure!(
        model.starts_with("gemini-"),
        "Choose a Gemini model in Antigravity and reconnect"
    );
    if model != current {
        s.rpc.stage("Selecting model");
        choose(&mut s.rpc, &mut s.catalog, &s.id, "model", model)
            .context("The active Gemini model changed. Reconnect before sending your project.")?;
    }
    if let Some(effort) = expected.and_then(|c| c.effort.as_deref()) {
        s.rpc.stage("Applying reasoning level");
        choose(&mut s.rpc, &mut s.catalog, &s.id, "thought_level", effort)
            .context("Selected reasoning effort is unavailable. Reconnect to refresh the list.")?;
        ensure!(
            current_model(&s.catalog) == model,
            "The active Gemini model changed. Reconnect before sending your project."
        );
    }
    // Antigravity has no switch for web research yet.
    options.web = false;
    let first = s.is_new();
    let (message, audio) = s.message(&r, &options, hears)?;
    let mut text = format!("Musician and session data (JSON)\n{}", message.data);
    if first {
        text = format!("{}\n\n{text}", *crate::producer::INSTRUCTIONS);
    }
    let mut prompt = vec![json!({"type":"text","text":text})];
    if let Some(wav) = audio {
        prompt.push(audio_part(&wav));
    }
    for f in &r.attachments {
        use crate::producer::attachments::Kind;
        match f.kind {
            Kind::Image(mime) => {
                ensure!(
                    s.catalog["images"] == true,
                    "This Antigravity client cannot accept images. Remove the image or switch providers."
                );
                prompt
                    .push(json!({"type":"image","mimeType":mime,"data":STANDARD.encode(&f.bytes)}));
            }
            Kind::Audio(_) if hears => prompt.push(audio_part(&f.bytes)),
            _ => {}
        }
    }
    let id = s.id.clone();
    let sounds = s.sounds.clone().unwrap_or_default();
    lock(&sounds).clear();
    s.run(&r, &message, hears, options, move |rpc| {
        // ACP allows only one active prompt. Wait for its terminal response before
        // continuing on the same session, without resending media or restarting tools.
        let mut batch = lock(&rpc.shared.steering).google_batch(&id, true);
        loop {
            if !batch.is_empty() {
                let text = format!("Apply these musician updates in order to the current request. Keep the existing draft and inspect it before repeating any edits.\n{}", Value::Array(batch));
                prompt.push(json!({"type":"text","text":text}));
            }
            let result = rpc.call("session/prompt", json!({"sessionId":id,"prompt":prompt}))?;
            let mut steering = lock(&rpc.shared.steering);
            ensure!(
                result["stopReason"] == "end_turn" ||
                    (result["stopReason"] == "cancelled" && steering.cancelling()),
                "Antigravity stopped before completing the turn"
            );
            let heard = std::mem::take(&mut *lock(&sounds));
            batch = steering.google_batch(&id, !heard.is_empty());
            if batch.is_empty() && heard.is_empty() {
                return Ok(());
            }
            prompt.clear();
            if !heard.is_empty() {
                let text = "Here is what you asked to hear, in order. Continue with the musician's request.";
                prompt.push(json!({"type":"text","text":text}));
                prompt.extend(heard.iter().map(audio_part));
            }
            rpc.answer.clear();
            rpc.stream = Default::default();
        }
    })
}
fn audio_part(wav: impl AsRef<[u8]>) -> Value {
    json!({"type":"audio","mimeType":"audio/wav","data":STANDARD.encode(wav)})
}
/// From 1.5.26 the client can show a server's tools to the model directly.
fn names_eager_servers(init: &Value) -> bool {
    let version = init["agentInfo"]["version"].as_str().unwrap_or_default();
    let digits = version.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = digits.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    (next(), next(), next()) >= (1, 5, 26)
}
