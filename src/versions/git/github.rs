//! GitHub is opt-in. The GitHub CLI owns sign-in. Only a reviewed, per-song
//! snapshot goes to the account's private repo, never a user's working tree.
use super::*;
use crate::skin::{InkButton, InkUi};

use serde_json::Value;

#[derive(Clone, PartialEq)]
struct Target {
    owner: String,
    id: Option<u64>,
    base: String,
    empty: bool,
}
impl Target {
    fn slug(&self) -> String {
        format!("{}/vibeprojects", self.owner)
    }
    fn url(&self) -> String {
        format!("https://github.com/{}", self.slug())
    }
}

fn gh(args: &[&str]) -> Result<String> {
    let mut command = Command::new("gh");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let out = command
        .args(args)
        .env("GH_HOST", "github.com")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .output()
        .context("Install GitHub CLI, then reopen Vibe.")?;
    if !out.status.success() && args.starts_with(&["auth", "login"]) {
        anyhow::bail!("Sign-in did not finish. Try again or run gh auth login in a terminal.");
    }
    let error = String::from_utf8_lossy(&out.stderr);
    ensure!(
        out.status.success(),
        "GitHub CLI: {}",
        error.trim().chars().take(300).collect::<String>()
    );
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn check() -> Result<Target> {
    git(&std::env::temp_dir(), &["--version"])?;
    gh(&["--version"])?;
    let owner = gh(&["api", "user", "--jq", ".login"])
        .context("Sign in to GitHub CLI or check your connection.")?;
    ensure!(
        !owner.is_empty()
            && owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Unexpected GitHub login"
    );
    let mut t = Target {
        owner,
        id: None,
        base: String::new(),
        empty: true,
    };
    let data = match gh(&["api", &format!("repos/{}", t.slug())]) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)?,
        Err(e) if e.to_string().contains("HTTP 404") => return Ok(t),
        Err(e) => return Err(e),
    };
    ensure!(
        data["private"] == true
            && data["visibility"] == "private"
            && data["full_name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(&t.slug())),
        "Use a private vibeprojects repository owned by this account. No songs were uploaded."
    );
    t.id = Some(data["id"].as_u64().context("Missing repository ID")?);
    t.base = data["default_branch"]
        .as_str()
        .context("Missing default branch")?
        .to_owned();
    t.empty = data["size"] == 0
        && gh(&[
            "api",
            &format!("repos/{}/branches?per_page=1", t.slug()),
            "--jq",
            "length",
        ])? == "0";
    Ok(t)
}

// Use gh only for the selected host. Never write a token or change global Git settings.
fn remote(cwd: &Path, args: &[&str]) -> Result<String> {
    let mut flags = vec![
        "-c",
        "credential.helper=",
        "-c",
        "credential.https://github.com.helper=!gh auth git-credential",
        "-c",
        "http.followRedirects=false",
        "-c",
        "push.followTags=false",
    ];
    flags.extend_from_slice(args);
    git(cwd, &flags)
}

fn prepare_remote(
    store: &Store,
    root: &Path,
    first: &str,
    name: &str,
    url: &str,
    pr: bool,
) -> Result<(PathBuf, String)> {
    // Fetch the branch and trees. The other songs' audio can stay on GitHub.
    remote(
        root,
        &[
            "clone",
            "-q",
            "--no-checkout",
            "--filter=blob:none",
            "--depth=1",
            "--single-branch",
            "--",
            url,
            "repo",
        ],
    )?;
    let repo = root.join("repo");
    // A partial clone can fetch missing blobs during a diff. The clone is
    // temporary, and its config contains a credential helper, never a token.
    if url.starts_with("https://github.com/") {
        git(
            &repo,
            &[
                "config",
                "credential.https://github.com.helper",
                "!gh auth git-credential",
            ],
        )?;
    }
    let populated = git(&repo, &["rev-parse", "--verify", "HEAD"]).is_ok();
    if populated {
        git(&repo, &["read-tree", "HEAD"])?;
    } else {
        ensure!(!pr, "Save the first song before opening a pull request");
    }
    let stage = repo.join("snapshot-work");
    fs::create_dir(&stage)?;
    fs::rename(root.join("snapshot"), stage.join("snapshot"))?;
    let saved = store.commit_song(&repo, &stage, name, first)?;
    Ok((repo, saved))
}

fn upload(
    store: Store,
    tmp: tempfile::TempDir,
    first: String,
    name: String,
    t: Target,
    pr: bool,
) -> Result<String> {
    ensure!(
        check()? == t && t.id.is_some(),
        "GitHub destination changed. Check the account again."
    );
    let (repo, saved) = prepare_remote(&store, tmp.path(), &first, &name, &t.url(), pr)?;
    if saved.contains("No changes") {
        return Ok("Already up to date on GitHub".into());
    }
    let branch = if pr {
        format!("vibe/{}", git(&repo, &["rev-parse", "--short=12", "HEAD"])?)
    } else {
        t.base.clone()
    };
    ensure!(
        check()? == t,
        "GitHub destination changed before upload. Check the account again."
    );
    remote(
        &repo,
        &[
            "push",
            "--porcelain",
            "--",
            &t.url(),
            &format!("HEAD:refs/heads/{branch}"),
        ],
    )
    .context("Push declined. Refresh before trying again. No remote changes were forced.")?;
    if !pr {
        return Ok(format!("Saved to {} · {branch}", t.slug()));
    }
    let url = gh(&[
        "api",
        &format!("repos/{}/pulls", t.slug()),
        "-f",
        &format!("title=Review {name}"),
        "-f",
        &format!("head={branch}"),
        "-f",
        &format!("base={}", t.base),
        "-f",
        "body=Review the song and its MVC history in Vibe before merging.",
        "--jq",
        ".html_url",
    ])
    .with_context(|| format!("Branch {branch} was pushed. Open the pull request on GitHub."))?;
    Ok(url)
}

#[derive(Default)]
pub(crate) struct Panel {
    target: Option<Target>,
    pending: Option<mpsc::Receiver<Result<(Target, String)>>>,
    status: String,
    tried: bool,
}
impl Panel {
    fn run(
        &mut self,
        ctx: &Context,
        status: &str,
        job: impl FnOnce() -> Result<(Target, String)> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.status = status.into();
        self.tried = true;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok((target, msg))) => {
                self.target = Some(target);
                self.status = msg;
            }
            Ok(Err(e)) => {
                self.target = None;
                self.status = format!("{e:#}");
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => self.status = "GitHub task interrupted".into(),
        }
        self.pending = None;
    }
}
impl Timeline {
    pub(crate) fn github_window(&mut self, ctx: &Context, song: &Project) {
        if !self.github_open {
            return;
        }
        let panel = &mut self.github;
        panel.poll();
        let mut send = None;
        crate::studio::studio_window(ctx, "GitHub", &mut self.github_open, 414., |ui| {
            ui.add_space(6.);
            ui.label(crate::skin::title("One private repo for your songs", 16.));
            ui.label("Each project gets its own folder in vibeprojects. GitHub CLI handles sign-in on this computer.");
            if panel.tried {
                ui.separator();
            }
            if panel.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&panel.status);
                });
                return;
            }
            if panel.status.starts_with("https://github.com/") {
                ui.hyperlink_to("View pull request", &panel.status);
            } else if !panel.status.is_empty() {
                ui.label(&panel.status);
            }
            if let Some(t) = panel.target.clone() {
                ui.label(crate::skin::title(t.slug(), 14.));
                if t.id.is_none() {
                    ui.label(
                        "Create an empty private repository. You can choose what to upload next.",
                    );
                    if ui.ink_button("Create private repository").clicked() {
                        panel.run(ctx, "Creating private repository…", move || {
                            ensure!(check()? == t, "Account changed. Rescan to continue.");
                            gh(&["repo", "create", &t.slug(), "--private"])?;
                            Ok((check()?, "Private repository created.".into()))
                        });
                    }
                } else {
                    ui.hyperlink_to(format!("Private · {}", t.base), t.url());
                    ui.label(format!("Save “{}” with recordings, lyrics and history, including checkpoint details and Producer thread titles. Everyone with access to the repo can read them.",song.name));
                    ui.horizontal_wrapped(|ui| {
                        if ui.ink_button("Save to GitHub").clicked() {
                            send = Some((t.clone(), false));
                        }
                        if ui
                            .add_enabled(!t.empty, InkButton::new("Open pull request"))
                            .on_disabled_hover_text(
                                "Save the first song to create the base branch.",
                            )
                            .clicked()
                        {
                            send = Some((t, true));
                        }
                    });
                }
            } else if panel.tried {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .ink_button("Sign in through browser")
                        .on_hover_text(
                            "Copy the GitHub device code to your clipboard and open the browser",
                        )
                        .clicked()
                    {
                        panel.run(
                            ctx,
                            "Paste the copied code in your browser to sign in…",
                            || {
                                gh(&[
                                    "auth",
                                    "login",
                                    "--hostname",
                                    "github.com",
                                    "--web",
                                    "--clipboard",
                                    "--git-protocol",
                                    "https",
                                    "--skip-ssh-key",
                                ])?;
                                Ok((check()?, String::new()))
                            },
                        );
                    }
                    ui.hyperlink_to("Get GitHub CLI", "https://cli.github.com/");
                    ui.hyperlink_to("Get Git", "https://git-scm.com/downloads");
                });
            }
            ui.separator();
            if ui
                .ink_button(if panel.tried {
                    "Rescan account"
                } else {
                    "Check GitHub sign-in"
                })
                .clicked()
            {
                panel.run(ctx, "Checking GitHub CLI…", || {
                    Ok((check()?, String::new()))
                });
            }
        });
        if let Some((target, pr)) = send {
            self.flush();
            self.start();
            let song = song.clone();
            let (tx, rx) = mpsc::channel();
            self.run(move |store| {
                let _ = tx.send((|| {
                    let tmp = tempfile::tempdir()?;
                    let first = store.prepare(tmp.path(), &song)?;
                    Ok::<_, anyhow::Error>((store, tmp, first, song.name))
                })());
                Ok(Event::Done)
            });
            self.refresh();
            self.github.run(ctx, "Saving your snapshot…", move || {
                let (store, tmp, first, name) = rx.recv()??;
                let msg = upload(store, tmp, first, name, target.clone(), pr)?;
                Ok((
                    Target {
                        empty: false,
                        ..target
                    },
                    msg,
                ))
            });
        }
    }
}

#[test]
fn isolated_publish_keeps_other_songs_and_opens_a_separate_branch() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    git(
        tmp.path(),
        &["init", "-q", "--bare", "--initial-branch=main", "hub"],
    )?;
    let store = Store(tmp.path().join("history"));
    let mut song = Project::demo();
    let hub = tmp.path().join("hub");
    let url = hub.to_str().unwrap();
    for i in 0..3 {
        let work = tempfile::tempdir()?;
        let source = if i == 1 {
            Store(tmp.path().join("other"))
        } else {
            Store(store.0.clone())
        };
        song.bpm = 120. + i as f32;
        let first = source.prepare(work.path(), &song)?;
        let (repo, _) = prepare_remote(&source, work.path(), &first, &song.name, url, i == 2)?;
        let target = if i == 2 {
            "HEAD:refs/heads/vibe/test"
        } else {
            "HEAD:refs/heads/main"
        };
        remote(&repo, &["push", "--", url, target])?;
    }
    assert_eq!(
        git(&hub, &["ls-tree", "--name-only", "main"])?
            .lines()
            .count(),
        2
    );
    let changes = git(&hub, &["diff", "--name-only", "main", "vibe/test"])?;
    assert_eq!(
        changes.lines().filter(|p| p.ends_with("song.vibe")).count(),
        1
    );
    assert_eq!(git(&hub, &["rev-list", "--count", "main"])?, "2");
    Ok(())
}
