//! Run the musician's unmodified Claude Code CLI. Each turn gets a fresh
//! process and a private MCP relay. Claude Code owns sign-in and billing.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

fn executable() -> Result<PathBuf> {
    Provider::Claude
        .executable()
        .ok_or_else(|| SignInRequired("Install Claude Code and run claude auth login.").into())
}

pub(super) fn connect() -> Result<Connected> {
    let dir = tempfile::tempdir()?;
    let out = command(Provider::Claude, &executable()?, dir.path(), false)?
        .args(["auth", "status", "--json"])
        .stdin(Stdio::null())
        .output()?;
    let info: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    ensure!(
        out.status.success() && info["loggedIn"] == true,
        SignInRequired("Run claude auth login in a terminal, then check sign-in again.")
    );
    // Use a transient fingerprint for the account-change check. Never put
    // status output, email or a session identifier in a thread or setting.
    let identity = format!(
        "{:x}",
        Sha256::digest(
            json!([
                info["authMethod"],
                info["apiProvider"],
                info["email"],
                info["orgId"]
            ])
            .to_string()
        )
    );
    Ok(Connected {
        identity,
        model: "sonnet".into(),
        models: ["sonnet", "opus", "haiku"]
            .map(|name| (name.to_owned(), false))
            .into(),
        efforts: ["sonnet", "opus"]
            .map(|name| {
                (
                    name.to_owned(),
                    vec!["low".into(), "medium".into(), "high".into()],
                )
            })
            .into(),
        ..Default::default()
    })
}

pub(super) fn send(
    shared: Arc<Shared>,
    r: Request,
    expected: Option<&Connected>,
    options: Options,
) -> Result<Output> {
    ensure!(
        !r.audio,
        "Listening is disabled for Claude. Remove the mix before sending."
    );
    let mut account = connect()?;
    let selected = expected.context("Connect Claude Code first")?;
    ensure!(
        account.identity == selected.identity,
        "Claude Code account changed. Reconnect before sharing this song."
    );
    ensure!(
        account.select_model(&selected.model),
        "Choose an available Claude model"
    );
    account.effort.clone_from(&selected.effort);
    let server = tools::Server::open()?;
    let dir = tempfile::Builder::new().prefix(SESSION).tempdir()?;
    let relay = dir.path().join("relay.json");
    let config = json!({"mcpServers":{(tools::NAME):{
        "command":tools::program()?,"args":[tools::FLAG],
        "env":server.env().into_iter().collect::<std::collections::BTreeMap<_,_>>()
    }}});
    fs::write(&relay, serde_json::to_vec(&config)?)?;
    let mut cmd = command(Provider::Claude, &executable()?, dir.path(), false)?;
    let allowed = crate::producer::tools()
        .as_array()
        .unwrap()
        .iter()
        .map(|t| format!("mcp__{}__{}", tools::NAME, t["name"].as_str().unwrap()))
        .collect::<Vec<_>>()
        .join(",");
    cmd.args([
        "--print",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
        "--allowedTools",
        &allowed,
        "--model",
        &account.model,
        "--mcp-config",
    ])
    .arg(&relay)
    .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
    if let Some(level) = account.checked_effort()? {
        cmd.args(["--effort", level]);
    }
    let rpc = Rpc::launch(cmd, dir, shared)?;
    let mut session = Session::new(rpc, (Provider::Claude, false), "", server, Value::Null);
    session.turn(r, Some(selected), options)
}

pub(super) fn turn(s: &mut Session, r: Request, mut options: Options) -> Result<Output> {
    ensure!(!r.audio, "Listening is disabled for Claude");
    options.listen = false;
    options.web = false;
    let (prompt, _) = s.message(&r, &options, false)?;
    let text = format!(
        "{}\nUse only the Vibe song tools. Listening is disabled. Use measurements and never claim to have heard audio.\nMusician and session data (JSON)\n{}",
        *crate::producer::INSTRUCTIONS,
        prompt.data
    );
    let mut content = vec![json!({"type":"text","text":text})];
    for file in &r.attachments {
        if let crate::producer::attachments::Kind::Image(mime) = file.kind {
            content.push(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":STANDARD.encode(&file.bytes)}}));
        }
    }
    s.run(&r,&prompt,false,options,move |rpc|{
        rpc.send(json!({"type":"user","message":{"role":"user","content":content}}))?;
        loop {
            let event=rpc.receive()?;
            match event["type"].as_str(){
                Some("assistant")=>{
                    if let Some(blocks)=event["message"]["content"].as_array(){
                        for block in blocks {
                            match block["type"].as_str(){
                                Some("text")=>rpc.answer.push_str(block["text"].as_str().unwrap_or_default()),
                                Some("tool_use")=>{
                                    rpc.shared.log.text(std::mem::take(&mut rpc.answer).trim());
                                    rpc.stage("Working");
                                }
                                _=>{}
                            }
                        }
                    }
                }
                Some("result")=>{
                    ensure!(event["subtype"]=="success" && event["is_error"]!=true,"Claude Code could not complete this turn. Check your sign-in, model access and usage in Claude Code.");
                    if let Some(result)=event["result"].as_str().filter(|s|!s.is_empty()){
                        rpc.answer=result.to_owned();
                    }
                    ensure!(rpc.answer.len()<=524288,"Producer response exceeded 512 KiB");
                    return Ok(());
                }
                _=>{}
            }
        }
    })
}
