//! Vibe's tools, offered to the official clients over the Model Context Protocol.
//!
//! The client runs the conversation, decides which tool to call and when to stop. It starts
//! `Vibe --vibe-tools` as a stdio server, which relays to this process on the loopback
//! interface. One random key per session keeps other local programs out.
use super::*;
use crate::producer::Answer;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};

pub const FLAG: &str = "--vibe-tools";
/// The server name shown to the clients, and the only one whose calls Vibe approves.
pub(super) const NAME: &str = "vibe";
const PORT: &str = "VIBE_TOOLS_PORT";
const KEY: &str = "VIBE_TOOLS_KEY";
const PROTOCOL: &str = "2025-06-18";
const MAX_LINE: u64 = 8_388_608;

pub(super) enum Work {
    /// One tool call waiting for the thread that owns the draft.
    Call {
        tool: String,
        args: Value,
        reply: mpsc::Sender<Answer>,
    },
    /// The client finished. Turn its last message and the draft into a proposal.
    Finish(String),
}

/// Where calls go. Empty between messages, when there is no draft to work on.
type Desk = Arc<Mutex<Option<mpsc::Sender<Work>>>>;

pub(super) struct Server {
    port: u16,
    key: String,
    desk: Desk,
    open: Arc<Mutex<Vec<TcpStream>>>,
    closed: Arc<AtomicBool>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, SeqCst);
        // Wake the accept loop, then release anything still connected.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        for s in lock(&self.open).drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
impl Server {
    pub fn open() -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let mut key = String::new();
        for _ in 0..4 {
            let n = getrandom::u64().map_err(|_| anyhow::anyhow!("No system randomness"))?;
            key.push_str(&format!("{n:016x}"));
        }
        let server = Self {
            port,
            key: key.clone(),
            desk: Default::default(),
            open: Default::default(),
            closed: Default::default(),
        };
        let (open, closed) = (server.open.clone(), server.closed.clone());
        let desk = server.desk.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if closed.load(SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let Ok(held) = stream.try_clone() else {
                    continue;
                };
                let mut list = lock(&open);
                if list.len() >= 16 {
                    let _ = list.remove(0).shutdown(Shutdown::Both);
                }
                list.push(held);
                drop(list);
                let (key, desk) = (key.clone(), desk.clone());
                thread::spawn(move || {
                    let _ = serve(stream, &key, &desk);
                });
            }
        });
        Ok(server)
    }
    /// Sends calls to the draft of the current message, or refuses them when there is none.
    pub fn attend(&self, work: Option<mpsc::Sender<Work>>) {
        *lock(&self.desk) = work
    }
    pub(super) fn env(&self) -> [(&'static str, String); 2] {
        [(PORT, self.port.to_string()), (KEY, self.key.clone())]
    }
    /// Codex thread configuration. The servers a musician set up for coding stay out of music
    /// sessions. Vibe's own tools only change an unsaved draft, so they never ask.
    pub fn codex(&self, others: &[String]) -> Result<Value> {
        let env: serde_json::Map<_, _> = self
            .env()
            .into_iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        let mut config = json!({});
        config[format!("mcp_servers.{NAME}")] = json!({
            "command": program()?, "args": [FLAG], "env": env,
            "default_tools_approval_mode": "approve", "tool_timeout_sec": 600,
            // Without its tools Cue could only talk, so a failed start is an error to show.
            "required": true,
            "supports_parallel_tool_calls": true
        });
        for name in others.iter().filter(|n| *n != NAME) {
            config[format!("mcp_servers.{name}.enabled")] = json!(false);
        }
        Ok(config)
    }
    pub fn acp(&self) -> Result<Value> {
        let env = self.env().map(|(k, v)| json!({"name":k,"value":v}));
        Ok(json!([{"name":NAME,"command":program()?,"args":[FLAG],"env":env}]))
    }
}

/// One tool call as a live diagnostic saw it.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Call {
    pub began: Instant,
    pub took: Duration,
    pub tool: String,
    pub args: Value,
    pub answer: String,
    pub failed: bool,
}
#[cfg(test)]
impl Call {
    /// Notes a call before it runs, so one that never ends still shows.
    pub fn begin(tool: &str, args: &Value) {
        super::lock(&CALLS).push(Self {
            began: Instant::now(),
            took: Duration::ZERO,
            tool: tool.into(),
            args: args.clone(),
            answer: "Still running".into(),
            failed: true,
        })
    }
    pub fn end(answer: &Answer) {
        if let Some(call) = super::lock(&CALLS).last_mut() {
            call.took = call.began.elapsed();
            call.answer = answer.text.clone();
            call.failed = answer.failed;
        }
    }
}
#[cfg(test)]
pub(crate) static CALLS: Mutex<Vec<Call>> = Mutex::new(vec![]);

/// The program a client starts for the relay: Vibe itself.
pub(super) fn program() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    // Opt-in live diagnostics run inside the test binary, next to a built Vibe.
    #[cfg(test)]
    if let Some(built) = env::var_os("VIBE_SMOKE_EXE") {
        return Ok(built.into());
    }
    Ok(exe)
}

fn serve(stream: TcpStream, key: &str, desk: &Desk) -> Result<()> {
    stream.set_nodelay(true)?;
    let mut out = stream.try_clone()?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut lines = BufReader::new(stream);
    let mut hello = String::new();
    lines.by_ref().take(256).read_line(&mut hello)?;
    if hello.trim_end() != key {
        out.shutdown(Shutdown::Both)?;
        bail!("Unknown caller");
    }
    lines.get_ref().set_read_timeout(None)?;
    loop {
        let mut line = vec![];
        if lines.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if message["id"].is_null() {
            continue; // A notification.
        }
        let mut reply = json!({"jsonrpc":"2.0","id":message["id"]});
        match answer(&message, desk) {
            Some(result) => reply["result"] = result,
            None => reply["error"] = json!({"code":-32601,"message":"Unavailable in Vibe"}),
        }
        let mut bytes = serde_json::to_vec(&reply)?;
        bytes.push(b'\n');
        out.write_all(&bytes)?;
    }
}
fn answer(message: &Value, desk: &Desk) -> Option<Value> {
    let params = &message["params"];
    match message["method"].as_str()? {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str().unwrap_or(PROTOCOL);
            let known = ["2024-11-05", "2025-03-26", PROTOCOL].contains(&wanted);
            Some(json!({
                "protocolVersion": if known { wanted } else { PROTOCOL },
                "capabilities": {"tools":{}},
                "serverInfo": {"name":NAME,"title":"Vibe","version":env!("CARGO_PKG_VERSION")},
                "instructions": "Read, edit and check the song that is open in Vibe. Edits land in it right away."
            }))
        }
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({"tools":crate::producer::tools()})),
        "tools/call" => {
            let (reply, result) = mpsc::channel();
            let work = lock(desk).clone()?;
            work.send(Work::Call {
                tool: params["name"].as_str().unwrap_or_default().into(),
                args: params["arguments"].clone(),
                reply,
            })
            .ok()?;
            drop(work);
            let answer = result.recv().ok()?;
            let mut content = vec![json!({"type":"text","text":answer.text})];
            for wav in answer.wavs {
                let data = STANDARD.encode(wav);
                content.push(json!({"type":"audio","mimeType":"audio/wav","data":data}));
            }
            Some(json!({"content":content,"isError":answer.failed}))
        }
        _ => None,
    }
}

/// True when an Antigravity permission request is for one of Vibe's own tools. Everything else,
/// including a command that merely mentions Vibe, is declined.
pub(super) fn ours(params: &Value) -> bool {
    const TOOLS: [&str; 7] = [
        "edit", "script", "inspect", "act", "plan", "ask", "remember",
    ];
    let call = &params["toolCall"];
    let input = &call["rawInput"];
    if input["CommandLine"].is_string() {
        return false;
    }
    let title = call["title"].as_str().unwrap_or_default().trim();
    let title = title.trim_end_matches('?');
    if let Some(tool) = title.strip_prefix("MCP Tool ") {
        return input["ServerName"] == NAME && input["ToolName"] == tool && TOOLS.contains(&tool);
    }
    title
        .strip_prefix("Run mcp_vibe_")
        .is_some_and(|tool| TOOLS.contains(&tool))
}
/// Allows one call, never a standing permission.
pub(super) fn allow_once(params: &Value) -> Option<Value> {
    let option = params["options"]
        .as_array()?
        .iter()
        .find(|o| o["kind"] == "allow_once")?;
    Some(json!({"outcome":{"outcome":"selected","optionId":option["optionId"]}}))
}

/// Runs in the process the client starts: copies its stdio to Vibe and back.
pub fn relay() -> Result<()> {
    let port: u16 = env::var(PORT)?.parse()?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_nodelay(true)?;
    stream.write_all(format!("{}\n", env::var(KEY)?).as_bytes())?;
    let mut back = stream.try_clone()?;
    let replies = thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        let mut buffer = vec![0; 65536];
        while let Ok(n @ 1..) = back.read(&mut buffer) {
            if out
                .write_all(&buffer[..n])
                .and_then(|_| out.flush())
                .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut stream);
        // No more requests. The reply still being written gets through.
        let _ = stream.shutdown(Shutdown::Write);
    });
    let _ = replies.join();
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    /// Speaks to a server the way the relay does.
    pub struct Peer {
        lines: BufReader<TcpStream>,
        out: TcpStream,
        seq: u32,
    }
    impl Peer {
        /// Connects with the environment a client was told to give the relay.
        pub fn from_config(config: &Value) -> Self {
            let env = &config["env"];
            let read = |k: &str| match env {
                Value::Array(list) => {
                    list.iter().find(|e| e["name"] == k).unwrap()["value"].clone()
                }
                map => map[k].clone(),
            };
            let (port, key) = (read(PORT), read(KEY));
            Self::new(port.as_str().unwrap(), key.as_str().unwrap()).unwrap()
        }
        pub fn new(port: &str, key: &str) -> Result<Self> {
            let mut out = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse()?))?;
            out.write_all(format!("{key}\n").as_bytes())?;
            Ok(Self {
                lines: BufReader::new(out.try_clone()?),
                out,
                seq: 0,
            })
        }
        pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
            self.seq += 1;
            let line =
                json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}).to_string();
            self.out.write_all(format!("{line}\n").as_bytes())?;
            let mut reply = String::new();
            ensure!(self.lines.read_line(&mut reply)? > 0, "Closed");
            Ok(serde_json::from_str(&reply)?)
        }
        pub fn tool(&mut self, name: &str, args: Value) -> Value {
            self.request("tools/call", json!({"name":name,"arguments":args}))
                .unwrap()["result"]
                .clone()
        }
    }
    #[test]
    fn the_server_answers_only_callers_with_the_key() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let server = Server::open()?;
        thread::spawn(move || {
            for work in rx {
                if let Work::Call { tool, args, reply } = work {
                    let _ = reply.send(Answer {
                        text: format!("{tool} {}", args["n"]),
                        wavs: vec![vec![1, 2, 3]],
                        failed: false,
                    });
                }
            }
        });
        let mut peer = Peer::from_config(&server.acp()?[0]);
        let hello = peer.request("initialize", json!({"protocolVersion":"2025-03-26"}))?;
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        let list = peer.request("tools/list", json!({}))?;
        assert_eq!(list["result"]["tools"][0]["name"], "edit");
        let idle = peer.request("tools/call", json!({"name":"inspect"}))?;
        assert_eq!(idle["error"]["code"], -32601);
        server.attend(Some(tx));
        let r = peer.tool("inspect", json!({"n":7}));
        assert_eq!(r["content"][0]["text"], "inspect 7");
        assert_eq!(r["content"][1]["data"], "AQID");
        let other = peer.request("resources/list", json!({}))?;
        assert_eq!(other["error"]["code"], -32601);
        let mut stranger = Peer::new(&server.port.to_string(), "wrong")?;
        assert!(stranger.request("tools/list", json!({})).is_err());
        let config = server.codex(&["files".into(), NAME.into()])?;
        assert_eq!(config["mcp_servers.files.enabled"], false);
        assert!(config.get("mcp_servers.vibe.enabled").is_none());
        drop(server);
        assert!(peer.request("ping", json!({})).is_err());
        Ok(())
    }
    #[test]
    fn only_vibes_own_tools_are_approved_and_only_once() {
        let ask = |title: &str, input: Value| json!({"toolCall":{"title":title,"rawInput":input}});
        assert!(ours(&ask("Run mcp_vibe_edit?", json!({}))));
        assert!(ours(&ask(
            "MCP Tool inspect",
            json!({"ServerName":"vibe","ToolName":"inspect"})
        )));
        for (title, input) in [
            ("Run mcp_other_edit?", json!({})),
            ("Run mcp_vibe_shell?", json!({})),
            ("Run mcp_vibe_edit?", json!({"CommandLine":"rm"})),
            (
                "MCP Tool edit",
                json!({"ServerName":"files","ToolName":"edit"}),
            ),
            ("Run command", json!({})),
        ] {
            assert!(!ours(&ask(title, input)), "{title}");
        }
        let options = json!({"options":[
            {"optionId":"always","kind":"allow_always"},{"optionId":"once","kind":"allow_once"}]});
        assert_eq!(allow_once(&options).unwrap()["outcome"]["optionId"], "once");
        assert!(allow_once(&json!({"options":[{"kind":"allow_always"}]})).is_none());
    }
}
