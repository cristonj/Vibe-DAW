//! One-click updates for Vibe and for the provider command-line clients.
//!
//! Vibe reads the latest GitHub release, downloads the package that matches
//! how this copy was installed, checks it against the release's SHA256SUMS
//! and installs it after the studio closes, then starts the new version.
//! Provider clients update themselves through their own `update` command.
//! Every network request goes to GitHub over HTTPS. Nothing about the
//! musician or their songs is sent.

use crate::providers::Provider;
use anyhow::{Context as _, Result, bail, ensure};
use eframe::egui::Context;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const LATEST: &str = "https://api.github.com/repos/cristonj/VibeDAW/releases/latest";
/// Where packages come from, under the repository's name and the one it had before.
const DOWNLOADS: [&str; 2] = [
    "https://github.com/cristonj/VibeDAW/releases/download/",
    "https://github.com/cristonj/Vibe-DAW/releases/download/",
];
/// The largest package Vibe will download. Releases are around 20 MB.
const MAX_PACKAGE: u64 = 400 * 1024 * 1024;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .user_agent(concat!("Vibe/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
});

/// Where Vibe's own update stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum AppUpdate {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(String),
    /// Download progress from 0 to 1.
    Downloading(String, f32),
    /// Verified and waiting for a restart.
    Ready(String),
    /// Handed to the system's package installer, which finishes the update.
    Handoff(String),
    Failed(String),
}

/// Where one provider client stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ClientUpdate {
    #[default]
    Unknown,
    Missing,
    /// The client is installed. `latest` is known only where a registry says.
    Installed {
        version: String,
        latest: Option<String>,
    },
    Updating(String),
    Updated {
        version: String,
        changed: bool,
    },
    Failed(String),
}

impl ClientUpdate {
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Installed { version, .. }
            | Self::Updated { version, .. }
            | Self::Updating(version) => {
                Some(version).filter(|v| !v.is_empty()).map(|v| v.as_str())
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Shared {
    app: AppUpdate,
    clients: [ClientUpdate; 3],
    package: Option<Package>,
    /// Why the system's installer did not open.
    trouble: Option<String>,
}

#[derive(Clone, Debug)]
struct Package {
    path: PathBuf,
    kind: Kind,
}

/// How this copy of Vibe was installed, and so which package replaces it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    WindowsInstaller,
    WindowsPortable,
    MacDisk,
    LinuxPortable,
    LinuxDebian,
}

impl Kind {
    fn detect(exe: &Path) -> Option<Self> {
        if cfg!(windows) {
            let installed = std::env::var_os("LOCALAPPDATA").is_some_and(|local| {
                exe.starts_with(Path::new(&local).join("Programs").join("Vibe"))
            });
            Some(if installed {
                Self::WindowsInstaller
            } else {
                Self::WindowsPortable
            })
        } else if cfg!(target_os = "macos") {
            Some(Self::MacDisk)
        } else if cfg!(target_os = "linux") {
            Some(Self::linux(exe))
        } else {
            None
        }
    }

    fn linux(exe: &Path) -> Self {
        // Only the package manager puts Vibe here. Others use /usr/local.
        // Linux adds the last word once a newer Vibe has replaced this one.
        if ["/usr/bin/vibe", "/usr/bin/vibe (deleted)"]
            .map(Path::new)
            .contains(&exe)
        {
            Self::LinuxDebian
        } else {
            Self::LinuxPortable
        }
    }

    fn asset(self) -> String {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        match self {
            Self::WindowsInstaller => "Vibe-Windows-x64.msi".into(),
            Self::WindowsPortable => "Vibe-Windows-x64.exe".into(),
            Self::MacDisk => "Vibe-macOS-universal.dmg".into(),
            Self::LinuxPortable => format!("Vibe-Linux-{arch}.tar.gz"),
            Self::LinuxDebian => format!("Vibe-Linux-{arch}.deb"),
        }
    }
}

/// Background update state shared with the studio.
#[derive(Clone, Default)]
pub struct Updates {
    shared: Arc<Mutex<Shared>>,
}

impl Updates {
    pub fn app(&self) -> AppUpdate {
        self.shared.lock().unwrap().app.clone()
    }

    pub fn client(&self, provider: Provider) -> ClientUpdate {
        self.shared.lock().unwrap().clients[provider as usize].clone()
    }

    /// Why the last update could not be handed over, told once.
    pub fn trouble(&self) -> Option<String> {
        self.shared.lock().unwrap().trouble.take()
    }

    /// The version a client could move to, when that is known to be newer.
    pub fn newer_client(&self, provider: Provider) -> Option<String> {
        match self.client(provider) {
            ClientUpdate::Installed { version, latest } => latest.filter(|l| newer(l, &version)),
            _ => None,
        }
    }

    fn set_app(&self, ctx: &Context, state: AppUpdate) {
        self.shared.lock().unwrap().app = state;
        ctx.request_repaint();
    }

    fn set_client(&self, ctx: &Context, provider: Provider, state: ClientUpdate) {
        self.shared.lock().unwrap().clients[provider as usize] = state;
        ctx.request_repaint();
    }

    /// Sample states for documentation captures. Never touches the network.
    pub fn example(&self) {
        let mut shared = self.shared.lock().unwrap();
        shared.app = AppUpdate::UpToDate;
        shared.clients = [
            ClientUpdate::Installed {
                version: "0.179.0".into(),
                latest: Some("0.181.0".into()),
            },
            ClientUpdate::Installed {
                version: "1.6.1".into(),
                latest: None,
            },
            ClientUpdate::Installed {
                version: "2.1.355".into(),
                latest: Some("2.1.355".into()),
            },
        ];
    }

    /// Ask GitHub for the latest release. Quiet unless something is newer.
    pub fn check(&self, ctx: &Context) {
        if matches!(
            self.app(),
            AppUpdate::Checking | AppUpdate::Downloading(..) | AppUpdate::Ready(_)
        ) {
            return;
        }
        self.set_app(ctx, AppUpdate::Checking);
        let (this, ctx) = (self.clone(), ctx.clone());
        std::thread::spawn(move || {
            let state = match latest() {
                Ok(release) if newer(&release.version, CURRENT) => {
                    AppUpdate::Available(release.version)
                }
                Ok(_) => AppUpdate::UpToDate,
                Err(e) => AppUpdate::Failed(format!("Could not check for updates. {e:#}")),
            };
            this.set_app(&ctx, state);
        });
    }

    /// Download and verify the latest release for this installation.
    pub fn download(&self, ctx: &Context) {
        if matches!(self.app(), AppUpdate::Downloading(..) | AppUpdate::Ready(_)) {
            return;
        }
        let (this, ctx) = (self.clone(), ctx.clone());
        self.set_app(&ctx, AppUpdate::Downloading(String::new(), 0.));
        std::thread::spawn(move || {
            let result = this.fetch(&ctx);
            let state = match result {
                Ok((version, package)) => {
                    this.shared.lock().unwrap().package = Some(package);
                    AppUpdate::Ready(version)
                }
                Err(e) => AppUpdate::Failed(format!("Update failed. {e:#}")),
            };
            this.set_app(&ctx, state);
        });
    }

    fn fetch(&self, ctx: &Context) -> Result<(String, Package)> {
        let exe = std::env::current_exe()?;
        let kind = Kind::detect(&exe).context("Updates are not available on this system")?;
        let release = latest()?;
        ensure!(
            newer(&release.version, CURRENT),
            "Vibe {CURRENT} is already the latest version"
        );
        let name = kind.asset();
        let url = release.url(&name)?;
        let sums = String::from_utf8(get(&release.url("SHA256SUMS.txt")?, 64 * 1024, |_| {})?)?;
        let expected =
            checksum(&sums, &name).context("The release has no checksum for this package")?;
        let version = release.version.clone();
        let data = get(&url, MAX_PACKAGE, |progress| {
            self.set_app(ctx, AppUpdate::Downloading(version.clone(), progress))
        })?;
        let actual = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        ensure!(
            actual == expected,
            "The download did not match its published checksum"
        );
        let dir = folder()?.join(&release.version);
        fs::create_dir_all(&dir)?;
        let path = dir.join(&name);
        fs::write(&path, &data)?;
        Ok((release.version, Package { path, kind }))
    }

    /// Install the verified package once the studio has closed, then start
    /// the new version. Returns false when the system installer finishes the
    /// job instead and Vibe should stay open.
    pub fn install(&self, ctx: &Context) -> Result<bool> {
        let Some(package) = self.shared.lock().unwrap().package.clone() else {
            bail!("Download the update first");
        };
        let exe = std::env::current_exe()?;
        match package.kind {
            Kind::LinuxDebian => {
                let version = match self.app() {
                    AppUpdate::Ready(v) => v,
                    _ => String::new(),
                };
                let (this, back, ready) = (self.clone(), ctx.clone(), version.clone());
                self.set_app(ctx, AppUpdate::Handoff(version));
                hand_over(
                    Command::new("xdg-open"),
                    visible(&package.path),
                    move |why| {
                        this.shared.lock().unwrap().trouble = Some(why);
                        this.set_app(&back, AppUpdate::Ready(ready));
                    },
                );
                return Ok(false);
            }
            Kind::WindowsPortable | Kind::LinuxPortable => replace_executable(&exe, &package)?,
            Kind::WindowsInstaller | Kind::MacDisk => {}
        }
        relaunch_after_exit(&exe, &package)?;
        Ok(true)
    }

    /// Read each provider client's version. Runs the clients, so only call
    /// it when someone opens the update controls.
    pub fn read_clients(&self, ctx: &Context) {
        for provider in Provider::ALL {
            if matches!(self.client(provider), ClientUpdate::Updating(_)) {
                continue;
            }
            let (this, ctx) = (self.clone(), ctx.clone());
            std::thread::spawn(move || {
                let state = match Client::find(provider) {
                    None => ClientUpdate::Missing,
                    Some(client) => match client.version() {
                        Ok(version) => ClientUpdate::Installed {
                            latest: package(provider).and_then(|p| npm_latest(p).ok()),
                            version,
                        },
                        Err(e) => ClientUpdate::Failed(format!("{e:#}")),
                    },
                };
                this.set_client(&ctx, provider, state);
            });
        }
    }

    /// Update one client and report the version it ends on.
    pub fn update_client(&self, ctx: &Context, provider: Provider) {
        let Some(client) = Client::find(provider) else {
            return;
        };
        let (before, latest) = match self.client(provider) {
            ClientUpdate::Installed {
                version, latest, ..
            } => (version, latest),
            ClientUpdate::Updated { version, .. } => (version, None),
            _ => (String::new(), None),
        };
        self.set_client(ctx, provider, ClientUpdate::Updating(before.clone()));
        let (this, ctx) = (self.clone(), ctx.clone());
        std::thread::spawn(move || {
            // An idle client would hold on to the program being replaced.
            crate::providers::leave(provider);
            let state = match client
                .update(provider, latest.as_deref())
                // What runs next may be a new copy somewhere else.
                .and_then(|()| Client::find(provider).unwrap_or(client).version())
            {
                Ok(version) => ClientUpdate::Updated {
                    changed: version != before,
                    version,
                },
                Err(e) => ClientUpdate::Failed(format!("{e:#}")),
            };
            this.set_client(&ctx, provider, state);
        });
    }
}

/// Remove what an earlier in-place update left behind.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(old_copy(&exe));
    }
    if let Ok(dir) = folder() {
        let _ = fs::remove_dir_all(dir);
    }
}

struct Release {
    version: String,
    assets: Vec<(String, String)>,
}

impl Release {
    fn url(&self, name: &str) -> Result<String> {
        let url = self
            .assets
            .iter()
            .find(|(asset, _)| asset == name)
            .map(|(_, url)| url.clone())
            .with_context(|| format!("The latest release has no {name}"))?;
        ensure!(
            DOWNLOADS.iter().any(|place| url.starts_with(place)),
            "Unexpected download location"
        );
        Ok(url)
    }
}

fn latest() -> Result<Release> {
    let body = get(LATEST, 1024 * 1024, |_| {})?;
    let json: serde_json::Value = serde_json::from_slice(&body)?;
    let tag = json["tag_name"]
        .as_str()
        .context("The release has no version")?;
    let version = tag.trim_start_matches('v').to_owned();
    ensure!(
        parse(&version).is_some(),
        "Unexpected release version {tag}"
    );
    let assets = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((
                a["name"].as_str()?.to_owned(),
                a["browser_download_url"].as_str()?.to_owned(),
            ))
        })
        .collect();
    Ok(Release { version, assets })
}

fn get(url: &str, limit: u64, mut progress: impl FnMut(f32)) -> Result<Vec<u8>> {
    let mut response = CLIENT.get(url).call()?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    ensure!(
        total.is_none_or(|t| t <= limit),
        "The download is larger than expected"
    );
    let mut reader = response.body_mut().with_config().limit(limit).reader();
    let mut data = Vec::with_capacity(total.unwrap_or(0) as usize);
    let mut chunk = vec![0; 256 * 1024];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
        if let Some(total) = total {
            progress(data.len() as f32 / total.max(1) as f32);
        }
    }
    Ok(data)
}

/// The hash for `name` in a `sha256sum` manifest.
fn checksum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/// Semantic version as numbers. Pre-release tags never count as newer.
fn parse(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

pub(crate) fn newer(candidate: &str, current: &str) -> bool {
    matches!((parse(candidate), parse(current)), (Some(a), Some(b)) if a > b)
}

fn folder() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("No home folder")?
        .join(".vibe")
        .join("updates"))
}

/// Where this computer keeps downloads. The name depends on its language.
fn downloads() -> Option<PathBuf> {
    let named = Command::new("xdg-user-dir")
        .arg("DOWNLOAD")
        .stdin(Stdio::null())
        .output()
        .ok()
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()));
    named
        .into_iter()
        .chain(std::env::home_dir().map(|home| home.join("Downloads")))
        .find(|folder| folder.is_absolute() && folder.is_dir())
}

/// Sandboxed installers cannot see hidden folders, so a package goes to the
/// downloads first.
fn visible(package: &Path) -> PathBuf {
    downloads()
        .zip(package.file_name())
        .map(|(folder, name)| folder.join(name))
        .filter(|to| fs::copy(package, to).is_ok())
        .unwrap_or_else(|| package.to_owned())
}

/// Opens a package in the system's installer. That can stay open for as long
/// as the installer does, so only an early failure means nothing opened.
fn hand_over(mut open: Command, package: PathBuf, failed: impl FnOnce(String) + Send + 'static) {
    std::thread::spawn(move || {
        let start = Instant::now();
        let opened = open
            .arg(&package)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !opened && start.elapsed() < Duration::from_secs(10) {
            failed(format!(
                "Your software installer did not open. Install the update from {}",
                package.display()
            ));
        }
    });
}

fn old_copy(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Swap the running executable for the new one. Both Windows and Linux let a
/// running program be renamed, so the next launch picks up the new file.
fn replace_executable(exe: &Path, package: &Package) -> Result<()> {
    let fresh = match package.kind {
        Kind::LinuxPortable => {
            let dir = package.path.with_extension("unpacked");
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir)?;
            let status = Command::new("tar")
                .arg("-xzf")
                .arg(&package.path)
                .arg("-C")
                .arg(&dir)
                .arg("Vibe/vibe")
                .status()
                .context("Could not unpack the update")?;
            ensure!(status.success(), "Could not unpack the update");
            dir.join("Vibe").join("vibe")
        }
        _ => package.path.clone(),
    };
    let old = old_copy(exe);
    let _ = fs::remove_file(&old);
    fs::rename(exe, &old)
        .context("Vibe's folder is not writable. Download the update from vibedaw.org instead")?;
    if let Err(e) = fs::copy(&fresh, exe) {
        let _ = fs::rename(&old, exe);
        return Err(e).context("Could not replace Vibe");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(exe, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Start a small helper that waits for this process to exit, finishes the
/// install and opens the new Vibe. Paths travel as arguments, never as code.
fn relaunch_after_exit(exe: &Path, package: &Package) -> Result<()> {
    let pid = std::process::id().to_string();
    let mut command = if cfg!(windows) {
        let script = package.path.with_file_name("install.ps1");
        let mut file = fs::File::create(&script)?;
        file.write_all(
            br#"param($ProcessId, $Package, $Vibe, $Kind)
Wait-Process -Id $ProcessId -ErrorAction SilentlyContinue
if ($Kind -eq 'msi') {
  $p = Start-Process msiexec.exe -ArgumentList @('/i', "`"$Package`"", '/passive', '/norestart') -Wait -PassThru
  if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010) { exit $p.ExitCode }
}
Start-Process -FilePath $Vibe
"#,
        )?;
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script)
        .arg(&pid)
        .arg(&package.path)
        .arg(exe)
        .arg(if package.kind == Kind::WindowsInstaller {
            "msi"
        } else {
            "exe"
        });
        c
    } else if package.kind == Kind::MacDisk {
        let bundle = exe
            .ancestors()
            .nth(3)
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .context("Vibe is not running from an app bundle")?;
        // From the disk image or Downloads macOS runs a copy that cannot change.
        let folder = bundle.parent().context("Vibe has no folder")?;
        tempfile::tempfile_in(folder).context(
            "Vibe cannot update itself here. Move it to Applications and open it there, or download the update from vibedaw.org",
        )?;
        let mut c = Command::new("/bin/sh");
        c.arg("-c")
            .arg(
                r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
mount=$(mktemp -d) && hdiutil attach -nobrowse -readonly -quiet -mountpoint "$mount" "$2" || { open "$3"; exit 1; }
app=$(find "$mount" -maxdepth 1 -name '*.app' | head -n 1)
work=$(mktemp -d "$(dirname "$3")/.vibe-update.XXXXXX")
if [ -d "$work" ] && ditto "$app" "$work/new.app" && mv "$3" "$work/old.app"; then
  mv "$work/new.app" "$3" || mv "$work/old.app" "$3"
fi
if [ -d "$work" ] && [ -d "$3" ]; then rm -rf "$work"; fi
hdiutil detach -quiet "$mount"
open "$3""#,
            )
            .arg("vibe-update")
            .arg(&pid)
            .arg(&package.path)
            .arg(bundle);
        c
    } else {
        let mut c = Command::new("/bin/sh");
        c.arg("-c")
            .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2""#)
            .arg("vibe-update")
            .arg(&pid)
            .arg(exe);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // DETACHED_PROCESS overrides CREATE_NO_WINDOW and can make Windows
        // PowerShell exit successfully without ever executing the script.
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().context("Could not start the installer")?;
    Ok(())
}

/// How a provider client was installed, which decides how it updates.
#[derive(Clone, Debug)]
struct Client {
    exe: PathBuf,
    /// The npm global prefix for clients installed with `npm install -g`.
    npm: Option<PathBuf>,
    /// Another app's private copy. Changing it would break that app.
    borrowed: bool,
}

impl Client {
    fn find(provider: Provider) -> Option<Self> {
        let exe = provider.executable()?;
        // Resolve symlinks, but keep a plain drive path that npm accepts on Windows.
        let real = fs::canonicalize(&exe)
            .ok()
            .map(|p| {
                let text = p.to_string_lossy();
                match text.strip_prefix(r"\\?\") {
                    Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
                    _ => p,
                }
            })
            .unwrap_or_else(|| exe.clone());
        let npm = real
            .ancestors()
            .filter(|p| p.file_name().is_some_and(|n| n == "node_modules"))
            .last()
            .and_then(Path::parent)
            .map(|dir| match dir.parent() {
                // Unix keeps globals in {prefix}/lib/node_modules.
                Some(prefix) if cfg!(unix) && dir.ends_with("lib") => prefix.to_path_buf(),
                _ => dir.to_path_buf(),
            });
        Some(Self {
            borrowed: exe.components().any(|c| c.as_os_str() == ".t3"),
            npm,
            exe,
        })
    }

    fn version(&self) -> Result<String> {
        let out = quiet(&self.exe).arg("--version").output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.split_whitespace()
            .rev()
            .find(|word| word.chars().next().is_some_and(|c| c.is_ascii_digit()))
            .map(|v| v.trim_start_matches('v').to_owned())
            .context("Could not read the client version")
    }

    /// Install `latest` from npm into the same prefix, or run the client's
    /// own updater. Codex's updater can pick a different npm on Windows.
    fn update(&self, provider: Provider, latest: Option<&str>) -> Result<()> {
        if self.borrowed {
            return self.adopt(&provider.home().context("No home folder")?);
        }
        let out = match (package(provider), &self.npm) {
            (Some(package), Some(prefix)) => {
                let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
                let spec = format!("{package}@{}", latest.unwrap_or("latest"));
                quiet(Path::new(npm))
                    .args([
                        "install",
                        "--global",
                        "--no-fund",
                        "--no-audit",
                        &spec,
                        "--prefix",
                    ])
                    .arg(prefix)
                    .output()
                    .context("Could not run npm")?
            }
            _ => quiet(&self.exe).arg("update").output()?,
        };
        done(&out)
    }

    /// Gives the musician their own copy of a client that came with another
    /// app, in its usual place, and updates that one. Vibe uses it from then on.
    fn adopt(&self, home: &Path) -> Result<()> {
        let own = home.join(self.exe.file_name().context("No program name")?);
        ensure!(!own.exists(), "{} is in the way", own.display());
        fs::create_dir_all(home)?;
        let result = fs::copy(&self.exe, &own)
            .context("Could not copy the client")
            .and_then(|_| done(&quiet(&own).arg("update").output()?));
        let copy = Self {
            exe: own.clone(),
            npm: None,
            borrowed: false,
        };
        // Nothing newer to have. The copy would only take up space.
        if result.is_err() || copy.version().ok() == self.version().ok() {
            let _ = fs::remove_file(&own);
        }
        // The updater leaves the previous program beside the new one.
        let stem = format!("{}.", own.file_name().unwrap_or_default().to_string_lossy());
        for entry in fs::read_dir(home).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&stem) && name.ends_with(".old") {
                let _ = fs::remove_file(entry.path());
            }
        }
        result
    }
}

/// Turns what an updater printed into one line for the musician.
fn done(out: &std::process::Output) -> Result<()> {
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("EBUSY") || err.contains("EPERM") {
        bail!(
            "Could not replace the client. Close apps that use it, such as T3 Code, then try again."
        )
    }
    let line = err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("The update did not finish");
    bail!("{}", line.trim())
}

/// Where a client's versions are published.
fn package(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::OpenAI => Some("@openai/codex"),
        Provider::Claude => Some("@anthropic-ai/claude-code"),
        Provider::Google => None,
    }
}

/// The newest published version of an npm package.
fn npm_latest(package: &str) -> Result<String> {
    let body = get(
        &format!("https://registry.npmjs.org/{package}/latest"),
        1024 * 1024,
        |_| {},
    )?;
    let json: serde_json::Value = serde_json::from_slice(&body)?;
    json["version"]
        .as_str()
        .filter(|v| parse(v).is_some())
        .map(str::to_owned)
        .context("The registry returned no version")
}

fn quiet(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically_and_ignore_prereleases() {
        assert!(newer("0.4.10", "0.4.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.4.0", "0.4.0"));
        assert!(!newer("0.3.9", "0.4.0"));
        assert!(!newer("0.5.0-beta", "0.4.0"));
        assert!(!newer("v0.5.0", "0.4.0"));
    }

    #[test]
    fn releases_only_download_from_the_project() {
        let asset = |name: &str, place: &str| (name.to_owned(), format!("{place}v9.0.0/{name}"));
        let release = Release {
            version: "9.0.0".into(),
            assets: vec![
                asset(
                    "Vibe-Windows-x64.msi",
                    "https://github.com/cristonj/VibeDAW/releases/download/",
                ),
                asset(
                    "Vibe-Windows-x64.exe",
                    "https://github.com/cristonj/Vibe-DAW/releases/download/",
                ),
                asset("SHA256SUMS.txt", "https://example.com/"),
                asset(
                    "Vibe-Linux-x64.deb",
                    "https://github.com/someone/VibeDAW/releases/download/",
                ),
            ],
        };
        assert!(release.url("Vibe-Windows-x64.msi").is_ok());
        assert!(release.url("Vibe-Windows-x64.exe").is_ok());
        assert!(release.url("SHA256SUMS.txt").is_err());
        assert!(release.url("Vibe-Linux-x64.deb").is_err());
        assert!(release.url("Vibe-macOS-universal.dmg").is_err());
    }

    #[test]
    fn checksums_match_exact_file_names() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  Vibe-Linux-x64.deb\n{b} *Vibe-Linux-x64.tar.gz\n");
        assert_eq!(checksum(&sums, "Vibe-Linux-x64.deb"), Some(a));
        assert_eq!(
            checksum(&sums, "Vibe-Linux-x64.tar.gz"),
            Some("b".repeat(64))
        );
        assert_eq!(checksum(&sums, "x64.deb"), None);
    }

    #[test]
    fn a_package_that_nothing_opens_names_its_place() {
        let mut fails = Command::new(std::env::current_exe().unwrap());
        fails.arg("--no-such-option");
        for open in [Command::new("no-such-program-here"), fails] {
            let (tx, rx) = std::sync::mpsc::channel();
            hand_over(open, "Vibe.deb".into(), move |why| tx.send(why).unwrap());
            let why = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(why.contains("did not open") && why.ends_with("Vibe.deb"));
        }
    }

    #[test]
    fn linux_knows_its_package_from_a_copy() {
        for (exe, kind) in [
            ("/usr/bin/vibe", Kind::LinuxDebian),
            ("/usr/bin/vibe (deleted)", Kind::LinuxDebian),
            ("/usr/local/bin/vibe", Kind::LinuxPortable),
            ("/home/me/Vibe/vibe", Kind::LinuxPortable),
        ] {
            assert_eq!(Kind::linux(Path::new(exe)), kind, "{exe}");
        }
    }

    #[test]
    fn package_matches_the_installation() {
        if cfg!(windows) {
            let local = std::env::var_os("LOCALAPPDATA").unwrap();
            let installed = Path::new(&local).join("Programs/Vibe/Vibe.exe");
            assert_eq!(Kind::detect(&installed), Some(Kind::WindowsInstaller));
            assert_eq!(
                Kind::detect(Path::new("D:/Tools/Vibe.exe")),
                Some(Kind::WindowsPortable)
            );
            assert_eq!(Kind::WindowsInstaller.asset(), "Vibe-Windows-x64.msi");
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Reads the real latest release and the installed provider clients.
    /// Run on purpose: `cargo test live_update_check -- --ignored --nocapture`.
    #[test]
    #[ignore = "network and local provider clients"]
    fn live_update_check() {
        let release = latest().expect("latest release");
        let kind = Kind::detect(&std::env::current_exe().unwrap()).unwrap();
        println!(
            "latest {} · newer {}",
            release.version,
            newer(&release.version, CURRENT)
        );
        println!(
            "package {} → {}",
            kind.asset(),
            release.url(&kind.asset()).unwrap()
        );
        let sums =
            String::from_utf8(get(&release.url("SHA256SUMS.txt").unwrap(), 65536, |_| {}).unwrap())
                .unwrap();
        println!("checksum {:?}", checksum(&sums, &kind.asset()));
        for provider in Provider::ALL {
            let client = Client::find(provider);
            let latest = package(provider).map(npm_latest);
            println!(
                "{provider:?} {client:?} {:?} latest {latest:?}",
                client.as_ref().map(Client::version)
            );
        }
    }
}
