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
/// `interactive` allows a browser sign-in, and only while connecting: a request never signs in.
pub(super) fn codex(
    rpc: &mut Rpc,
    r: Option<Request>,
    expected: Option<&Connected>,
    interactive: bool,
) -> Result<Output> {
    initialize_codex(rpc)?;
    let identity = chatgpt(rpc, interactive && r.is_none(), |url| {
        webbrowser::open(url)?;
        Ok(())
    })?;
    ensure!(
        expected.is_none_or(|x| x.identity == identity),
        "ChatGPT account changed. Reconnect before sharing your project."
    );
    let rows = codex_models(rpc)?;
    let model = rows
        .iter()
        .find(|m| expected.map_or(m["isDefault"] == true, |c| m["model"] == c.model))
        .or_else(|| {
            if expected.is_none() {
                rows.first()
            } else {
                None
            }
        })
        .and_then(|m| m["model"].as_str())
        .context(if expected.is_some() {
            "Selected model is unavailable. Reconnect to refresh the list."
        } else {
            "No available Codex model"
        })?;
    let efforts = codex_efforts(&rows);
    // Check the choice against this catalog, not the one the picker was filled from.
    let effort = expected
        .map(|c| {
            Connected {
                efforts: efforts.clone(),
                ..c.clone()
            }
            .checked_effort()
            .map(|e| e.map(str::to_owned))
        })
        .transpose()?
        .flatten();
    let Some(r) = r else {
        return Ok(Output::Connected(Connected {
            model: model.into(),
            models: rows
                .iter()
                .filter_map(|m| {
                    m["model"]
                        .as_str()
                        .map(|id| (id.into(), audio_model(&rows, id)))
                })
                .collect(),
            efforts,
            effort,
            audio: audio_model(&rows, model),
            identity,
        }));
    };
    if r.audio {
        ensure!(
            audio_model(&rows, model),
            "Codex model has no audio input. Uncheck Mix and try again."
        );
    }
    let (mut prompt, audio) = rpc.prepare(&r)?;
    let supports = audio_model(&rows, model);
    prompt.configure(&rpc.options, supports)?;
    rpc.stage("Opening session");
    let offer = Offer::new(&r, &rpc.options)?;
    let mut config = offer.server.codex(&coding_servers(rpc)?)?;
    config["web_search"] = json!(if rpc.options.web { "live" } else { "disabled" });
    let thread = rpc.call(
        "thread/start",
        json!({
            "model":model,"modelProvider":"openai","sandbox":"read-only","approvalPolicy":"never",
            "config":config,"ephemeral":true,"cwd":rpc.dir.path(),"developerInstructions":prompt.instructions
        }),
    )?;
    ensure!(
        thread["modelProvider"] == "openai" && thread["sandbox"]["type"] == "readOnly",
        "Codex could not start a read-only OpenAI session"
    );
    let id = thread["thread"]["id"]
        .as_str()
        .context("Missing Codex thread ID")?;
    ensure!(
        thread["model"] == model || r.audio,
        "Selected model is unavailable. Reconnect to refresh the list."
    );
    let mut input = vec![json!({"type":"text","text":prompt.data,"text_elements":[]})];
    if let Some(wav) = audio {
        ensure!(
            audio_model(&rows, thread["model"].as_str().unwrap_or_default()),
            "Codex model has no audio input. Uncheck Mix and try again."
        );
        ensure!(
            thread["model"] == model,
            "Selected model changed. Reconnect to refresh the list."
        );
        let path = rpc.dir.path().join("mix.wav");
        fs::write(&path, wav)?;
        input.push(json!({"type":"localAudio","path":path}));
    }
    let mut params = json!({"threadId":id,"input":input});
    if let Some(effort) = effort {
        params["effort"] = effort.into();
    }
    rpc.agent(&r, &prompt, supports, offer, move |rpc| {
        let turn = rpc.call("turn/start", params)?;
        loop {
            let m = rpc.receive()?;
            if m["method"] == "turn/completed" && m["params"]["turn"]["id"] == turn["turn"]["id"] {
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
