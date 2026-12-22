//! Runs official CLI sessions and delivers progress and results to Producer.

use crate::{
    audio,
    model::Project,
    producer::{Prompt, Proposal, Request},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use tempfile::TempDir;

mod claude;
mod google;
pub mod ledger;
mod report;
use crate::producer::Options;
pub use report::{Limit, Report, report};
mod progress;
mod session;
mod steering;
use session::Session;
pub use session::{Conversation, close, warm};
pub mod tools;
pub mod work;
pub use progress::Activity;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize)]
pub enum Provider {
    #[default]
    OpenAI,
    Google,
    Claude,
}
// Settings and archived chats before Claude used a boolean named "google".
impl<'de> serde::Deserialize<'de> for Provider {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Bool(true) => Ok(Self::Google),
            Value::Bool(false) => Ok(Self::OpenAI),
            Value::String(name) => Self::ALL
                .into_iter()
                .find(|p| format!("{p:?}") == name)
                .ok_or_else(|| serde::de::Error::custom("Unknown provider")),
            _ => Err(serde::de::Error::custom("Invalid provider")),
        }
    }
}
impl Provider {
    pub const ALL: [Self; 3] = [Self::OpenAI, Self::Google, Self::Claude];
    pub fn title(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI · Codex",
            Self::Google => "Google · Antigravity",
            Self::Claude => "Anthropic · Claude Code",
        }
    }
    pub fn install(self) -> &'static str {
        match self {
            Self::OpenAI => "https://developers.openai.com/codex/cli/",
            Self::Google => "https://antigravity.google/docs/cli/",
            Self::Claude => "https://code.claude.com/docs/en/setup",
        }
    }
    /// Where the provider shows the plan and what it costs.
    pub fn usage(self) -> Option<&'static str> {
        match self {
            Self::OpenAI => Some("https://chatgpt.com/codex/settings/usage"),
            Self::Claude => Some("https://claude.ai/settings/usage"),
            Self::Google => None,
        }
    }
    /// Where the official installer puts the client.
    pub fn home(self) -> Option<PathBuf> {
        #[cfg(windows)]
        if self == Self::Google {
            return Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("agy/bin"));
        }
        Some(env::home_dir()?.join(".local/bin"))
    }
    pub fn executable(self) -> Option<PathBuf> {
        let name = match self {
            Self::OpenAI => "codex",
            Self::Google => "agy",
            Self::Claude => "claude",
        };
        let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
        let mut candidates = vec![];
        if let Some(path) = env::var_os(format!("VIBE_{}", name.to_uppercase())) {
            candidates.push(PathBuf::from(path));
        }
        let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect();
        if let Some(home) = env::home_dir() {
            dirs.push(home.join(".local/bin"));
        }
        dirs.extend(self.home());
        #[cfg(unix)]
        dirs.extend(desktop_bins());
        // Another app's private copy serves until the musician has one.
        if self == Self::Google
            && let Some(dir) = env::home_dir().and_then(|home| t3_client_dir(&home))
        {
            dirs.push(dir);
        }
        for dir in dirs {
            candidates.push(dir.join(&exe));
            // npm's Windows shim is a shell script. Launch the official native binary directly.
            #[cfg(windows)]
            if self == Self::OpenAI {
                let (arch, triplet) = if cfg!(target_arch = "aarch64") {
                    ("arm64", "aarch64")
                } else {
                    ("x64", "x86_64")
                };
                for base in ["node_modules/@openai/codex/node_modules", "node_modules"] {
                    let vendor = dir.join(format!(
                        "{base}/@openai/codex-win32-{arch}/vendor/{triplet}-pc-windows-msvc"
                    ));
                    candidates.push(vendor.join("bin/codex.exe"));
                    candidates.push(vendor.join("codex/codex.exe"));
                }
            }
        }
        candidates.into_iter().find(|p| executable_file(p))
    }
}

#[cfg(windows)]
fn executable_file(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        && path.is_file()
}

#[cfg(unix)]
fn executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

// Finder and Linux launchers may not inherit the login shell's PATH.
#[cfg(unix)]
fn desktop_bins() -> Vec<PathBuf> {
    let mut bins: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if let Some(home) = env::home_dir() {
        for dir in [
            ".cargo/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".bun/bin",
            ".local/share/pnpm",
        ] {
            bins.push(home.join(dir));
        }
    }
    bins
}
fn t3_client_dir(home: &Path) -> Option<PathBuf> {
    let platform = match env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        n => n,
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        n => n,
    };
    let base = home.join(format!(".t3/tools/antigravity-acp/{platform}-{arch}"));
    let meta = fs::read(base.join("active.json"))
        .ok()
        .and_then(|s| serde_json::from_slice::<Value>(&s).ok())?;
    let id = meta["releaseId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))?;
    Some(base.join("versions").join(id))
}

#[cfg(windows)]
fn logout_command(path: &Path) -> Option<String> {
    let native = path.components().collect::<PathBuf>();
    let path = native.to_str()?;
    if path.chars().any(char::is_control) {
        return None;
    }
    // A PowerShell single-quoted literal also prevents variable or subexpression expansion.
    if path.contains(['\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}']) {
        return None;
    }
    let escaped = path.replace('\'', "''");
    Some(format!("& '{}' logout", escaped))
}
#[cfg(unix)]
fn logout_command(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    if path.chars().any(char::is_control) {
        return None;
    }
    Some(format!("'{}' logout", path.replace('\'', "'\\''")))
}
pub fn google_logout_command() -> Option<String> {
    logout_command(&Provider::Google.executable()?)
}
#[derive(Clone, Default)]
pub struct Connected {
    pub models: Vec<(String, bool)>,
    /// Reasoning choices each model advertised. Models without any are omitted.
    pub efforts: Vec<(String, Vec<String>)>,
    pub identity: String,
    pub model: String,
    /// `None` leaves the provider's own default in place.
    pub effort: Option<String>,
    pub audio: bool,
}
impl Connected {
    /// Returns false, changing nothing, when the model was not advertised.
    pub fn select_model(&mut self, model: &str) -> bool {
        if model == self.model {
            return true;
        }
        let Some((id, audio)) = self.models.iter().find(|(id, _)| id == model) else {
            return false;
        };
        self.model = id.clone();
        self.audio = *audio;
        self.effort = None;
        true
    }
    pub fn available_efforts(&self) -> &[String] {
        self.efforts
            .iter()
            .find(|(id, _)| *id == self.model)
            .map_or(&[], |(_, efforts)| efforts.as_slice())
    }
    fn checked_effort(&self) -> Result<Option<&str>> {
        let effort = self.effort.as_deref();
        ensure!(
            effort.is_none_or(|e| self.available_efforts().iter().any(|x| x == e)),
            "Selected reasoning effort is unavailable. Reconnect to refresh the list."
        );
        Ok(effort)
    }
}
/// The provider has no usable saved sign-in. `Job::resume` reports this as signed out.
#[derive(Debug)]
struct SignInRequired(&'static str);
impl std::fmt::Display for SignInRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SignInRequired {}
fn resumed(result: Result<Output>) -> Result<Output> {
    match result {
        Err(e) if e.is::<SignInRequired>() => Ok(Output::SignedOut),
        other => other,
    }
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
/// State the UI and worker share. Locks are only held for an assignment or a kill signal.
#[derive(Default)]
struct Shared {
    cancel: AtomicBool,
    // The setup watchdog ends only after the entire prompt reaches the CLI.
    submitted: AtomicBool,
    progress: Mutex<progress::Status>,
    log: work::Log,
    draft: Arc<Mutex<Option<Project>>>,
    steering: Mutex<steering::Steering>,
    finished: OnceLock<Instant>,
    process: Mutex<Option<Child>>,
}
// One value per request, moved twice. Boxing it would not pay.
#[allow(clippy::large_enum_variant)]
pub enum Output {
    Connected(Connected),
    SignedOut,
    Reply(Proposal),
}
pub struct Job {
    pub result: Receiver<Result<Output>>,
    shared: Arc<Shared>,
}
impl Drop for Job {
    /// Stops the provider here and leaves reaping and cleanup to the worker, so the UI never
    /// waits. A process still being spawned is stopped by the worker's next cancellation check.
    fn drop(&mut self) {
        self.shared.cancel.store(true, SeqCst);
        if let Some(process) = lock(&self.shared.process).as_mut() {
            let _ = process.kill();
        }
    }
}
impl Job {
    #[cfg(test)]
    pub(crate) fn fixture() -> (Self, std::sync::mpsc::Sender<Result<Output>>) {
        let (tx, result) = std::sync::mpsc::channel();
        (
            Self {
                result,
                shared: Arc::new(Shared::default()),
            },
            tx,
        )
    }
    pub fn start(
        provider: Provider,
        request: Option<Request>,
        expected: Option<Connected>,
    ) -> Self {
        Self::with_options(provider, request, expected, Options::default())
    }
    pub fn with_options(
        provider: Provider,
        request: Option<Request>,
        expected: Option<Connected>,
        options: Options,
    ) -> Self {
        Self::spawn(move |shared| match request {
            Some(request) => {
                lock(&shared.steering).connecting = provider != Provider::Claude;
                session::send(provider, shared, request, expected.as_ref(), options)
            }
            None if provider == Provider::Claude => claude::sign_in(&shared).map(Output::Connected),
            None => connect(
                &mut Rpc::configured(provider, shared, false)?,
                provider,
                true,
            ),
        })
    }
    /// Restores a sign-in the official client already saved. Never opens a browser or starts a
    /// login: without a saved sign-in, or without the client, this yields `Output::SignedOut`.
    pub fn resume(provider: Provider) -> Self {
        Self::spawn(move |shared| {
            if provider == Provider::Claude {
                return resumed(claude::connect().map(Output::Connected));
            }
            resumed(
                Rpc::configured(provider, shared, false)
                    .and_then(|mut rpc| connect(&mut rpc, provider, false)),
            )
        })
    }
    /// Latest visible assistant text, or a short activity label. Safe to call every frame.
    pub fn rows(&self, archive: bool) -> Vec<work::Row> {
        self.shared.log.snapshot(archive)
    }
    /// The draft as of the latest edit, if it changed since the last call.
    pub fn draft(&self) -> Option<Project> {
        lock(&self.shared.draft).take()
    }
    /// Adds to the message in progress. False when its client cannot take more now.
    pub fn steer(&self, text: &str, selection: crate::producer::MessageFocus) -> bool {
        lock(&self.shared.steering).add(text, selection)
    }
    pub fn steering_updates(&self) -> Vec<(String, &'static str)> {
        lock(&self.shared.steering).updates()
    }
    pub fn can_steer(&self) -> bool {
        lock(&self.shared.steering).open()
    }
    /// What was added too late for the reply to consider.
    pub fn unsent(&self) -> Vec<(String, crate::producer::MessageFocus)> {
        lock(&self.shared.steering).close()
    }
    pub fn progress(&self) -> String {
        let (stage, preview) = lock(&self.shared.progress).display();
        preview.map_or_else(|| format!("{stage}…"), |s| s.to_string())
    }
    pub fn activity(&self) -> Activity {
        lock(&self.shared.progress).activity()
    }
    /// Use the worker clock even if the window was minimized when the reply arrived.
    pub fn worked_since(&self, started: Instant) -> Duration {
        self.shared
            .finished
            .get()
            .copied()
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(started)
    }
    /// At most eight recent stage transitions, timed from the start of this job.
    pub fn milestones(&self) -> Vec<(&'static str, Duration)> {
        lock(&self.shared.progress).milestones()
    }
    /// Signs out with the provider's own client.
    pub fn sign_out(provider: Provider) -> Self {
        if provider == Provider::OpenAI {
            return Self::logout();
        }
        close();
        Self::spawn(move |_| {
            let exe = provider
                .executable()
                .ok_or(SignInRequired("Install the official CLI first."))?;
            let dir = tempfile::tempdir()?;
            let mut cmd = command::bare(&exe, dir.path())?;
            if provider == Provider::Claude {
                cmd.arg("auth");
            }
            let status = cmd.arg("logout").stdin(Stdio::null()).status()?;
            ensure!(
                status.success(),
                "Sign-out unconfirmed. Try it in the provider's own app."
            );
            Ok(Output::SignedOut)
        })
    }
    pub fn logout() -> Self {
        close();
        Self::spawn(|shared| {
            let mut rpc = Rpc::configured(Provider::OpenAI, shared, false)?;
            initialize_codex(&mut rpc)?;
            logout(&mut rpc)
        })
    }
    fn spawn(f: impl FnOnce(Arc<Shared>) -> Result<Output> + Send + 'static) -> Self {
        let (tx, result) = mpsc::sync_channel(1);
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        thread::spawn(move || {
            let output = f(worker.clone());
            let _ = worker.finished.set(Instant::now());
            let _ = tx.send(output);
        });
        Self { result, shared }
    }
}

/// Checks the account and what it offers. `interactive` may open a browser to sign in.
fn connect(rpc: &mut Rpc, provider: Provider, interactive: bool) -> Result<Output> {
    match provider {
        Provider::Claude => claude::connect(),
        Provider::OpenAI => codex::connect(rpc, interactive),
        Provider::Google => google::connect(rpc, interactive, google::saved_personal_login),
    }
    .map(Output::Connected)
}

mod command;
use command::command;
/// A worker can lose the race with app exit and leave a mix behind. An active
/// turn may be older than the cleanup threshold, even in a different Vibe process.
const LEASE: &str = ".vibe-live";
fn session_lease(dir: &Path) -> Result<fs::File> {
    let lease = fs::File::create_new(dir.join(LEASE))?;
    lease.try_lock()?;
    Ok(lease)
}

fn can_reclaim(dir: &Path) -> bool {
    match fs::File::open(dir.join(LEASE)) {
        Ok(lease) => lease.try_lock().is_ok(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound, // pre-0.3.1 folder
    }
}

fn sweep_abandoned_sessions(temp: &Path) {
    for entry in fs::read_dir(temp).into_iter().flatten().flatten() {
        let abandoned = entry.file_name().to_string_lossy().starts_with(SESSION)
            && entry.metadata().is_ok_and(|m| {
                m.is_dir()
                    && m.modified()
                        .ok()
                        .and_then(|t| SystemTime::now().duration_since(t).ok())
                        .is_some_and(|age| age > Duration::from_secs(3600))
            });
        if abandoned && can_reclaim(&entry.path()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
const SESSION: &str = "vibe-session-";
/// Time to connect and hand over a message. The reply itself has no deadline.
const SETUP: Duration = Duration::from_secs(480);
struct Rpc {
    /// Messages with the job they belong to.
    input: mpsc::SyncSender<(Value, Arc<Shared>)>,
    lines: Receiver<Value>,
    // Release the lock before TempDir removes the working directory.
    _lease: fs::File,
    dir: TempDir,
    deadline: Instant,
    shared: Arc<Shared>,
    seq: u32,
    root_thread: Option<String>,
    answer: String,
    stream: progress::Stream,
    meter: ledger::Meter,
}
impl Drop for Rpc {
    fn drop(&mut self) {
        // Release the lock before waiting: the UI may be cancelling this job.
        let process = lock(&self.shared.process).take();
        if let Some(mut process) = process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}
impl Rpc {
    fn configured(provider: Provider, shared: Arc<Shared>, web: bool) -> Result<Self> {
        let exe = provider
            .executable()
            .ok_or(SignInRequired("Install the official CLI first. See Setup."))?;
        sweep_abandoned_sessions(&env::temp_dir());
        let dir = tempfile::Builder::new().prefix(SESSION).tempdir()?;
        let cmd = command(provider, &exe, dir.path(), web)?;
        Self::launch(cmd, dir, shared)
    }
    fn launch(mut cmd: Command, dir: TempDir, shared: Arc<Shared>) -> Result<Self> {
        ensure!(!shared.cancel.load(SeqCst), "Cancelled");
        let lease = session_lease(dir.path())?;
        let mut process = cmd.spawn().context("Could not start provider CLI")?;
        // A stalled client can fill the OS pipe while receiving a WAV. Keep cancellation
        // and the deadline independent of both directions of stdio.
        let mut stdin = process.stdin.take().unwrap();
        let (input, writes) = mpsc::sync_channel::<(Value, Arc<Shared>)>(16);
        thread::spawn(move || {
            for (msg, job) in writes {
                let Ok(mut bytes) = serde_json::to_vec(&msg) else {
                    break;
                };
                bytes.push(b'\n');
                if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
                if is_prompt(&msg) {
                    job.submitted.store(true, SeqCst);
                    lock(&job.progress).sent();
                }
            }
        });
        let stdout = process.stdout.take().unwrap();
        // Cancelling from here on kills the process directly. `check` covers the gap since spawn.
        *lock(&shared.process) = Some(process);
        let (tx, lines) = mpsc::sync_channel(64);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = vec![];
                if !matches!(
                    reader.by_ref().take(8_388_608).read_until(b'\n', &mut line),
                    Ok(1..=8_388_607)
                ) {
                    break;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let rpc = Self {
            input,
            lines,
            _lease: lease,
            dir,
            deadline: Instant::now() + SETUP,
            shared,
            seq: 0,
            root_thread: None,
            answer: String::new(),
            stream: Default::default(),
            meter: Default::default(),
        };
        rpc.check()?;
        Ok(rpc)
    }
    fn stage(&self, stage: &'static str) {
        lock(&self.shared.progress).stage(stage);
    }
    fn check(&self) -> Result<()> {
        ensure!(!self.shared.cancel.load(SeqCst), "Cancelled");
        ensure!(
            self.shared.submitted.load(SeqCst) || Instant::now() < self.deadline,
            "The provider did not finish connecting or accepting the request. Check the CLI and retry."
        );
        Ok(())
    }
    fn send(&mut self, v: Value) -> Result<()> {
        self.check()?;
        self.input
            .try_send((v, self.shared.clone()))
            .map_err(|_| anyhow::anyhow!("Provider stopped accepting requests"))?;
        Ok(())
    }
    fn receive(&mut self) -> Result<Value> {
        loop {
            self.check()?;
            self.steer()?;
            let v = match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => v,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Provider closed the connection. Update the CLI and reconnect."),
            };
            lock(&self.shared.steering).answered(&v);
            self.meter.read(&v);
            let method = v["method"].as_str().unwrap_or_default();
            if !method.is_empty() && !v["id"].is_null() {
                let params = &v["params"];
                let result = match method {
                    // Only Vibe's own tools may run, one call at a time.
                    "session/request_permission" if lock(&self.shared.steering).cancelling() => {
                        Some(json!({"outcome":{"outcome":"cancelled"}}))
                    }
                    "session/request_permission" => Some(
                        tools::allow_once(params)
                            .filter(|_| tools::ours(params))
                            .unwrap_or_else(|| json!({"outcome":{"outcome":"cancelled"}})),
                    ),
                    "mcpServer/elicitation/request" => {
                        let ours = params["serverName"] == tools::NAME;
                        Some(json!({"action":if ours { "accept" } else { "decline" }}))
                    }
                    _ => None,
                };
                self.send(match result {
                    Some(result) => json!({"jsonrpc":"2.0","id":v["id"],"result":result}),
                    None => json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Unavailable in Vibe"}}),
                })?;
                continue;
            }
            let params = &v["params"];
            let update = &params["update"];
            // Child output and completion belong to the child, never the musician's turn.
            if let (Some(root), Some(id)) = (&self.root_thread, params["threadId"].as_str())
                && root != id
            {
                continue;
            }
            if method == "session/update"
                && update["sessionUpdate"] == "agent_message_chunk"
                && update["content"]["type"] == "text"
            {
                self.answer
                    .push_str(update["content"]["text"].as_str().unwrap_or_default());
            }
            // Text before a tool call is commentary. The reply is what follows the last one.
            if method == "session/update" && update["sessionUpdate"] == "tool_call" {
                self.shared
                    .log
                    .text(std::mem::take(&mut self.answer).trim());
            }
            let item = &params["item"];
            if method == "item/completed" && item["type"] == "agentMessage" {
                let text = item["text"].as_str().unwrap_or_default();
                if item["phase"] == "commentary" {
                    self.shared.log.text(text)
                } else {
                    self.answer = text.into()
                }
            }
            ensure!(
                self.answer.len() <= 524288,
                "Producer response exceeded 512 KiB"
            );
            self.shared.log.event(method, params);
            let event = self.stream.update(method, params);
            self.show(event);
            return Ok(v);
        }
    }
    fn show(&mut self, event: Option<progress::Event>) {
        let Some(event) = event else { return };
        lock(&self.shared.progress).event(event);
        for (label, args) in self.stream.drafted() {
            self.shared.log.start(label, args);
        }
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        let mut message = json!({"jsonrpc":"2.0","id":self.seq,"method":method});
        if !params.is_null() {
            message["params"] = params;
        }
        if is_prompt(&message) {
            self.stage("Sending request");
        }
        self.send(message)?;
        loop {
            let mut v = self.receive()?;
            if v["id"] != self.seq {
                continue;
            }
            if !v["error"].is_null() {
                let code = v["error"]["code"].as_i64().unwrap_or_default();
                if code == -32000 {
                    bail!(SignInRequired(
                        "Sign in through the provider and reconnect."
                    ))
                }
                bail!(
                    "Provider declined {method} ({code}). Check sign-in, plan access and CLI version."
                )
            }
            lock(&self.shared.progress).event(progress::Event::Reply);
            return Ok(v["result"].take());
        }
    }
}
fn is_prompt(message: &Value) -> bool {
    message["type"] == "user"
        || matches!(
            message["method"].as_str(),
            Some("turn/start" | "session/prompt")
        )
}
mod codex;
use codex::*;
#[cfg(test)]
mod tests;
