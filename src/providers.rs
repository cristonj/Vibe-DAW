//! Runs official CLI sessions and delivers progress and results to Producer.

use crate::{
    audio,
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
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use tempfile::TempDir;

mod google;
mod progress;
pub use progress::Activity;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    OpenAI,
    Google,
}
impl Provider {
    pub fn title(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI · Codex",
            Self::Google => "Google · Antigravity",
        }
    }
    pub fn install(self) -> &'static str {
        match self {
            Self::OpenAI => "https://developers.openai.com/codex/cli/",
            Self::Google => "https://antigravity.google/docs/cli/",
        }
    }
    pub fn executable(self) -> Option<PathBuf> {
        let name = if self == Self::OpenAI { "codex" } else { "agy" };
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
            if self == Self::Google
                && let Some(dir) = t3_client_dir(&home)
            {
                dirs.push(dir);
            }
        }
        #[cfg(windows)]
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("agy/bin"))
        }
        #[cfg(unix)]
        dirs.extend(desktop_bins());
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
        Self::launch(provider, move |rpc| match provider {
            Provider::OpenAI => codex(rpc, request, expected.as_ref(), true),
            Provider::Google => google::exchange(
                rpc,
                request,
                expected.as_ref(),
                true,
                google::saved_personal_login,
            ),
        })
    }
    /// Restores a sign-in the official client already saved. Never opens a browser or starts a
    /// login: without a saved sign-in, or without the client, this yields `Output::SignedOut`.
    pub fn resume(provider: Provider) -> Self {
        Self::spawn(move |shared| {
            resumed(
                Rpc::start(provider, shared).and_then(|mut rpc| match provider {
                    Provider::OpenAI => codex(&mut rpc, None, None, false),
                    Provider::Google => {
                        google::exchange(&mut rpc, None, None, false, google::saved_personal_login)
                    }
                }),
            )
        })
    }
    /// Latest visible assistant text, or a short activity label. Safe to call every frame.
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
    pub fn logout() -> Self {
        Self::launch(Provider::OpenAI, |rpc| {
            initialize_codex(rpc)?;
            logout(rpc)
        })
    }
    fn launch(
        provider: Provider,
        f: impl FnOnce(&mut Rpc) -> Result<Output> + Send + 'static,
    ) -> Self {
        Self::spawn(move |shared| f(&mut Rpc::start(provider, shared)?))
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

fn command(provider: Provider, exe: &Path, dir: &Path) -> Result<Command> {
    let mut cmd = Command::new(exe);
    #[cfg(unix)]
    {
        // npm clients can use /usr/bin/env node. Provide the selected tool's
        // directory to its child process only, without sourcing shell profiles.
        let paths = env::var_os("PATH").unwrap_or_default();
        let mut bins: Vec<_> = env::split_paths(&paths)
            .filter(|p| p.is_absolute())
            .collect();
        if let Some(parent) = exe.parent() {
            bins.push(parent.to_owned());
        }
        bins.extend(desktop_bins());
        cmd.env("PATH", env::join_paths(bins)?);
    }
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    for key in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
        "OPENAI_API_BASE",
        "OPENAI_ORG_ID",
        "OPENAI_PROJECT_ID",
        "OPENAI_ACCESS_TOKEN",
        "CHATGPT_ACCESS_TOKEN",
        "CODEX_ACCESS_TOKEN",
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
        "AGY_API_KEY",
        "AGY_ADC_AUTH",
        "AGY_API_KEY_AUTH",
        "AGY_GEMINI_API_KEY",
        "GEMINI_API_KEY_AUTH",
        "GOOGLE_GENAI_USE_ENTERPRISE",
        "ANTIGRAVITY_API_KEY",
        "AGY_ACP_ENABLE_GATEWAY_AUTH",
        // Keeps the profile where `google::saved_personal_login` checks it.
        "GEMINI_HOME",
    ] {
        cmd.env_remove(key);
    }
    match provider {
        Provider::OpenAI => {
            // Use the official client's existing profile. Codex alone loads or refreshes
            // credentials. Require a ChatGPT account before starting any project turn.
            cmd.args([
                "app-server",
                "--stdio",
                "-c",
                "model_provider=\"openai\"",
                "-c",
                "features.hooks=false",
                "-c",
                "mcp_servers={}",
                "-c",
                "notify=[]",
                "-c",
                "features.shell_tool=false",
                "-c",
                "features.apps=false",
                "-c",
                "features.unified_exec=false",
                "-c",
                "features.browser_use=false",
                "-c",
                "features.computer_use=false",
                "-c",
                "features.image_generation=false",
                "-c",
                "features.plugins=false",
                "-c",
                "web_search=\"disabled\"",
            ]);
        }
        Provider::Google => {
            cmd.args([
                "acp",
                "--app-data-dir",
                "vibe-desktop",
                "--include-default-customizations=false",
                "--sandbox",
            ]);
        }
    }
    Ok(cmd)
}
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
struct Rpc {
    input: mpsc::SyncSender<Value>,
    lines: Receiver<Value>,
    // Release the lock before TempDir removes the working directory.
    _lease: fs::File,
    dir: TempDir,
    deadline: Instant,
    shared: Arc<Shared>,
    seq: u32,
    answer: String,
    stream: progress::Stream,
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
    fn start(provider: Provider, shared: Arc<Shared>) -> Result<Self> {
        let exe = provider
            .executable()
            .ok_or(SignInRequired("Install the official CLI first. See Setup."))?;
        sweep_abandoned_sessions(&env::temp_dir());
        let dir = tempfile::Builder::new().prefix(SESSION).tempdir()?;
        let cmd = command(provider, &exe, dir.path())?;
        Self::launch(cmd, dir, shared)
    }
    fn launch(mut cmd: Command, dir: TempDir, shared: Arc<Shared>) -> Result<Self> {
        ensure!(!shared.cancel.load(SeqCst), "Cancelled");
        let lease = session_lease(dir.path())?;
        let mut process = cmd.spawn().context("Could not start provider CLI")?;
        // A stalled client can fill the OS pipe while receiving a WAV. Keep cancellation
        // and the deadline independent of both directions of stdio.
        let mut stdin = process.stdin.take().unwrap();
        let (input, writes) = mpsc::sync_channel::<Value>(16);
        let writer = shared.clone();
        thread::spawn(move || {
            for msg in writes {
                let Ok(mut bytes) = serde_json::to_vec(&msg) else {
                    break;
                };
                bytes.push(b'\n');
                if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
                if is_prompt(&msg) {
                    writer.submitted.store(true, SeqCst);
                    lock(&writer.progress).sent();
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
                    reader.by_ref().take(2_097_152).read_until(b'\n', &mut line),
                    Ok(1..=2_097_151)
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
            deadline: Instant::now() + Duration::from_secs(240),
            shared,
            seq: 0,
            answer: String::new(),
            stream: Default::default(),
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
            .try_send(v)
            .map_err(|_| anyhow::anyhow!("Provider stopped accepting requests"))?;
        Ok(())
    }
    fn receive(&mut self) -> Result<Value> {
        loop {
            self.check()?;
            let v = match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => v,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Provider closed the connection. Update the CLI and reconnect."),
            };
            let method = v["method"].as_str().unwrap_or_default();
            if !method.is_empty() && !v["id"].is_null() {
                let denied = if method == "session/request_permission" {
                    json!({"jsonrpc":"2.0","id":v["id"],"result":{"outcome":{"outcome":"cancelled"}}})
                } else {
                    json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Unavailable in Vibe"}})
                };
                self.send(denied)?;
                continue;
            }
            let params = &v["params"];
            let update = &params["update"];
            if method == "session/update"
                && update["sessionUpdate"] == "agent_message_chunk"
                && update["content"]["type"] == "text"
            {
                self.answer
                    .push_str(update["content"]["text"].as_str().unwrap_or_default());
            }
            let item = &params["item"];
            if method == "item/completed"
                && item["type"] == "agentMessage"
                && item["phase"] != "commentary"
            {
                self.answer = item["text"].as_str().unwrap_or_default().into()
            }
            ensure!(
                self.answer.len() <= 524288,
                "Producer response exceeded 512 KiB"
            );
            if let Some(event) = self.stream.update(method, params) {
                lock(&self.shared.progress).event(event);
            }
            return Ok(v);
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
    fn prepare(&self, r: &Request) -> Result<(Prompt, Option<Vec<u8>>)> {
        let audio = if r.audio {
            self.stage("Rendering mix");
            Some(audio::preview(&r.project, r.beat)?)
        } else {
            None
        };
        self.stage("Preparing your project");
        Ok((r.prepare(audio.as_deref())?, audio))
    }
    fn reply(&self, r: &Request, prompt: &Prompt) -> Result<Output> {
        self.stage("Checking response");
        let proposal =
            prompt.resolve(&self.answer, r, &|| self.shared.cancel.load(SeqCst), &|s| {
                self.stage(s)
            })?;
        ensure!(!self.shared.cancel.load(SeqCst), "Cancelled");
        Ok(Output::Reply(proposal))
    }
}
fn is_prompt(message: &Value) -> bool {
    matches!(
        message["method"].as_str(),
        Some("turn/start" | "session/prompt")
    )
}
fn client() -> Value {
    json!({"name":"vibe_desktop","title":"Vibe","version":env!("CARGO_PKG_VERSION")})
}
fn identity(account: &Value) -> Result<String> {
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
fn logout(rpc: &mut Rpc) -> Result<Output> {
    rpc.call("account/logout", Value::Null)?;
    Ok(Output::SignedOut)
}
fn chatgpt(rpc: &mut Rpc, connect: bool, open: impl FnOnce(&str) -> Result<()>) -> Result<String> {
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
fn audio_model(rows: &[Value], id: &str) -> bool {
    rows.iter().any(|m| {
        m["model"] == id
            && m["inputModalities"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == "audio"))
    })
}
fn codex_models(rpc: &mut Rpc) -> Result<Vec<Value>> {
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
fn codex_efforts(rows: &[Value]) -> Vec<(String, Vec<String>)> {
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
fn initialize_codex(rpc: &mut Rpc) -> Result<()> {
    rpc.call(
        "initialize",
        json!({"clientInfo":client(),"capabilities":null}),
    )?;
    rpc.send(json!({"jsonrpc":"2.0","method":"initialized"}))?;
    Ok(())
}
/// `interactive` allows a browser sign-in, and only while connecting: a request never signs in.
fn codex(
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
    let (prompt, audio) = rpc.prepare(&r)?;
    rpc.stage("Opening session");
    let thread = rpc.call(
        "thread/start",
        json!({
            "model":model,"modelProvider":"openai","sandbox":"read-only","approvalPolicy":"never",
            "ephemeral":true,"cwd":rpc.dir.path(),"developerInstructions":prompt.instructions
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
    let turn = rpc.call("turn/start", params)?;
    loop {
        let m = rpc.receive()?;
        if m["method"] == "turn/completed" && m["params"]["turn"]["id"] == turn["turn"]["id"] {
            ensure!(
                m["params"]["turn"]["status"] == "completed",
                "Codex could not finish. Check your plan and the model's audio support."
            );
            return rpc.reply(&r, &prompt);
        }
    }
}
#[cfg(test)]
mod tests;
