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

fn cli(cmd: &mut Command) {
    cmd.args([
        "--print",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
    ])
    .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
    // Those are for programming.
    .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1")
    .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
}

fn identity() -> Result<String> {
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
    Ok(identity)
}

/// Starts the client and says hello. No song, user message, MCP server or tool is supplied.
pub(super) fn hello(wait: Duration) -> Result<Rpc> {
    let dir = tempfile::tempdir()?;
    let mut cmd = command(Provider::Claude, &executable()?, dir.path(), false)?;
    cli(&mut cmd);
    let mut rpc = Rpc::launch(cmd, dir, Arc::default())?;
    rpc.deadline = Instant::now() + wait;
    rpc.send(json!({"type":"control_request","request_id":"vibe-models","request":{"subtype":"initialize"}}))?;
    Ok(rpc)
}
// Claude Code includes secondary versions (overflow rows) and exact IDs in its SDK handshake.
fn discover() -> Result<Connected> {
    let mut rpc = hello(Duration::from_secs(10))?;
    loop {
        let msg = rpc.receive()?;
        if msg["type"] == "control_response" && msg["response"]["request_id"] == "vibe-models" {
            return catalog(&msg["response"]["response"]["models"]);
        }
    }
}

fn catalog(rows: &Value) -> Result<Connected> {
    let mut out = Connected::default();
    for row in rows
        .as_array()
        .context("Claude Code did not report models")?
    {
        let Some(value) = row["value"].as_str() else {
            continue;
        };
        let levels: Vec<String> = row["supportedEffortLevels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| matches!(*s, "low" | "medium" | "high" | "xhigh" | "max"))
            .map(str::to_string)
            .collect();
        // Keep the moving aliases available to existing chats, and let the
        // musician choose the exact version independently of future updates.
        for id in [row["resolvedModel"].as_str(), Some(value)]
            .into_iter()
            .flatten()
        {
            if id.is_empty()
                || id.starts_with('-')
                || id.len() > 256
                || id.contains(char::is_control)
                || out.models.iter().any(|(v, _)| v == id)
            {
                continue;
            }
            if !levels.is_empty() && row["supportsEffort"] != false {
                out.efforts.push((id.to_owned(), levels.clone()));
            }
            out.models.push((id.to_owned(), false));
        }
    }
    let first = out.models.first().context("No Claude Code models")?;
    out.model = out
        .models
        .iter()
        .find(|(id, _)| id == "sonnet")
        .unwrap_or(first)
        .0
        .clone();
    Ok(out)
}

pub(super) fn connect() -> Result<Connected> {
    let identity = identity()?;
    let mut account = discover().unwrap_or_else(|_| Connected {
        model: "sonnet".into(),
        models: ["sonnet", "opus", "haiku"]
            .map(|s| (s.to_string(), false))
            .into(),
        efforts: ["sonnet", "opus"]
            .map(|s| {
                (
                    s.to_string(),
                    vec!["low".into(), "medium".into(), "high".into()],
                )
            })
            .into(),
        ..Default::default()
    });
    account.identity = identity;
    Ok(account)
}

/// Connects, and lets Claude Code sign in by itself when it has not yet.
pub(super) fn sign_in(shared: &Shared) -> Result<Connected> {
    let first = connect();
    if !cfg!(windows) || !first.as_ref().is_err_and(|e| e.is::<SignInRequired>()) {
        return first;
    }
    lock(&shared.progress).stage("Finish signing in in the window that opened");
    // Its sign-in talks to the person, so it gets a real window of its own.
    let mut cmd = Command::new(executable()?);
    cmd.args(["auth", "login"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0010);
    }
    let mut child = cmd.spawn()?;
    while child.try_wait()?.is_none() {
        if shared.cancel.load(SeqCst) {
            let _ = child.kill();
            bail!("Cancelled");
        }
        thread::sleep(Duration::from_millis(200));
    }
    connect()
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
    let current = identity()?;
    let selected = expected.context("Connect Claude Code first")?;
    ensure!(
        current == selected.identity,
        "Claude Code account changed. Reconnect before sharing this song."
    );
    ensure!(
        selected.models.iter().any(|(id, _)| id == &selected.model),
        "Choose an available Claude model"
    );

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
    cli(&mut cmd);
    cmd.args([
        "--allowedTools",
        &allowed,
        "--model",
        &selected.model,
        "--mcp-config",
    ])
    .arg(&relay);
    // In place of Claude Code's own instructions for programming. A file, since they are
    // longer than some systems allow on a command line.
    let instructions = dir.path().join("cue.md");
    fs::write(&instructions, &*crate::producer::INSTRUCTIONS)?;
    cmd.arg("--system-prompt-file").arg(&instructions);
    if let Some(level) = selected.checked_effort()? {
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
    let mut content = vec![json!({"type":"text","text":prompt.data.to_string()})];
    for file in &r.attachments {
        if let crate::producer::attachments::Kind::Image(mime) = file.kind {
            content.push(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":STANDARD.encode(&file.bytes)}}));
        }
    }
    s.run(&r,&prompt,false,options,move |rpc|{
        rpc.send(json!({"type":"user","message":{"role":"user","content":content}}))?;
        loop {
            let event=rpc.receive()?;
            let shown=rpc.stream.claude(&event);
            rpc.show(shown);
            match event["type"].as_str(){
                Some("assistant")=>{
                    if let Some(blocks)=event["message"]["content"].as_array(){
                        for block in blocks {
                            match block["type"].as_str(){
                                Some("text")=>rpc.answer.push_str(block["text"].as_str().unwrap_or_default()),
                                Some("tool_use")=>{
                                    rpc.shared.log.text(std::mem::take(&mut rpc.answer).trim());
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
                    ensure!(rpc.answer.len()<=524288,"Cue response exceeded 512 KiB");
                    return Ok(());
                }
                _=>{}
            }
        }
    })
}

#[test]
fn claude_versions_and_effort_follow_cli() -> Result<()> {
    let mut c = catalog(&json!([
        {"value":"default","resolvedModel":"claude-opus-5-6","supportedEffortLevels":["high","xhigh","max"]},
        {"value":"opus","resolvedModel":"claude-opus-5-6","supportedEffortLevels":["high","xhigh","max"]},
        {"value":"claude-opus-5-5","overflow":true,"supportedEffortLevels":["low","high"]},
        {"value":"haiku","resolvedModel":"claude-haiku-4-5","supportsEffort":false},
        {"value":"--bad"}
    ]))?;
    assert_eq!(c.models.len(), 6);
    assert!(c.select_model("claude-opus-5-6"));
    assert_eq!(c.available_efforts(), ["high", "xhigh", "max"]);
    assert!(c.select_model("claude-opus-5-5"));
    assert_eq!(c.available_efforts(), ["low", "high"]);
    assert!(c.select_model("claude-haiku-4-5"));
    assert!(c.available_efforts().is_empty());
    assert!(!c.select_model("--bad"));
    assert!(catalog(&json!([])).is_err());
    Ok(())
}
#[test]
#[ignore = "requires local Claude Code"]
fn local_claude_model_handshake() -> Result<()> {
    let c = discover()?;
    println!(
        "{} Claude model choices, {} with effort control",
        c.models.len(),
        c.efforts.len()
    );
    assert!(c.models.iter().any(|(k, _)| k.starts_with("claude-")));
    Ok(())
}
