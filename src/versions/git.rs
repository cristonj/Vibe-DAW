//! One Git commit per explicit save. Musical branches stay inside each song so
//! switching versions never checks out, stages or rewinds another project.
use super::*;
use anyhow::Context as _;
use std::process::{Command, Stdio};
pub(crate) mod github;

impl Timeline {
    pub fn save_to_git(&mut self, folder: PathBuf, project: &Project) {
        self.flush();
        self.start();
        let song = project.clone();
        self.run(move |store| {
            let msg = store.save_git(&folder, &song)?;
            Ok(Event::GitSaved(msg))
        });
        self.refresh();
    }
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(key);
    }
    let out = cmd
        .current_dir(root)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .context("Install Git and restart Vibe to save locally")?;
    ensure!(
        out.status.success(),
        "Git {}: {}",
        args[0],
        String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(400)
            .collect::<String>()
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn repository(folder: &Path) -> Result<PathBuf> {
    let mut root = folder.canonicalize()?;
    if !root.join(".git").exists() && root.file_name().is_none_or(|s| s != "vibeprojects") {
        root.push("vibeprojects");
    }
    ensure!(!root.is_symlink(), "Choose the repository folder directly");
    fs::create_dir_all(&root)?;
    if !root.join(".git").exists() {
        ensure!(
            fs::read_dir(&root)?.next().is_none(),
            "Choose an empty vibeprojects folder or a Git repository"
        );
        git(&root, &["init", "-q", "-b", "main"])?;
    }
    ensure!(
        git(&root, &["rev-parse", "--is-inside-work-tree"])? == "true",
        "Choose a Git working directory"
    );
    git(&root, &["symbolic-ref", "--quiet", "HEAD"]).context("Switch to a branch before saving")?;
    Ok(root)
}

fn song_directory(repo: &Path, name: &str, first: &str) -> Result<String> {
    let suffix = format!("-{}", &first[..16]);
    if git(repo, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        for dir in git(repo, &["ls-tree", "-d", "--name-only", "HEAD"])?.lines() {
            if dir.ends_with(&suffix)
                && dir.starts_with("song-")
                && dir.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Ok(dir.to_owned());
            }
        }
    }
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    Ok(format!(
        "song-{}{suffix}",
        if slug.is_empty() {
            "untitled"
        } else {
            &slug[..slug.len().min(42)]
        }
    ))
}

impl Store {
    fn save_git(&self, folder: &Path, song: &Project) -> Result<String> {
        let repo = repository(folder)?;
        let stage = tempfile::tempdir_in(&repo)?;
        let first = self.prepare(stage.path(), song)?;
        self.commit_song(&repo, stage.path(), &song.name, &first)
    }
    fn prepare(&self, stage: &Path, song: &Project) -> Result<String> {
        let snapshot = stage.join("snapshot");
        fs::create_dir(&snapshot)?;
        let archive = Store(snapshot.join("song.vibe-versions"));
        crate::files::save(song, &snapshot.join("song.vibe"))?;
        let first = {
            let _guard = self.lock()?;
            let mut refs = self.refs()?;
            let head = refs["HEAD"].clone();
            let root = self.snapshot(song)?;
            if refs
                .get(&head)
                .map(|tip| self.node(tip))
                .transpose()?
                .is_none_or(|cp| cp.root != root)
            {
                self.append(
                    &mut refs,
                    head,
                    song,
                    Author::Musician,
                    "Saved to Git".into(),
                    None,
                )?;
            }
            // Never scoop up the whole sidecar: exclude deleted branches, abandoned
            // objects, locks and unrelated files, even if they look like media.
            refs.retain(|key, _| !key.contains('/') || key.starts_with("tag/"));
            let first = self
                .graph(&refs, None, usize::MAX)?
                .into_iter()
                .find(|e| e.checkpoint.parents.is_empty())
                .context("Missing song origin")?
                .hash;
            archive.publish(&refs)?;
            fs::copy(self.0.join("FORMAT"), archive.0.join("FORMAT"))?;
            for path in self.reachable(refs)? {
                ensure!(path.symlink_metadata()?.is_file(), "Missing history object");
                let dest = archive.0.join(path.strip_prefix(&self.0)?);
                fs::create_dir_all(dest.parent().unwrap())?;
                fs::copy(path, dest)?;
            }
            first
        };
        archive.write_log(&snapshot.join("history.json"))?;
        fs::remove_file(archive.0.join(".lock"))?;
        fs::write(
            snapshot.join(".gitattributes"),
            "* -text\n*.bin binary\n*.zst binary\n",
        )?;
        fs::write(snapshot.join(".gitignore"), "/song.vibe-versions/.lock\n")?;
        Ok(first)
    }
    fn commit_song(&self, repo: &Path, stage: &Path, name: &str, first: &str) -> Result<String> {
        let snapshot = stage.join("snapshot");
        let dir = song_directory(repo, name, first)?;
        let dest = repo.join(&dir);
        let in_place = dest
            .join("song.vibe-versions")
            .canonicalize()
            .is_ok_and(|p| self.0.canonicalize().is_ok_and(|source| p == source));
        ensure!(
            !dest.is_symlink(),
            "Choose a repository without a linked song folder"
        );
        if dest.exists() && !in_place {
            ensure!(
                !git(repo, &["ls-files", "--", &dir])?.is_empty()
                    && git(
                        repo,
                        &["status", "--porcelain", "--untracked-files=all", "--", &dir]
                    )?
                    .is_empty(),
                "This song has local Git changes. Commit or move them before exporting again."
            );
        }
        let metadata = format!("{dir}/song.vibe-versions/versions.json");
        ensure!(
            git(repo, &["diff", "--cached", "--name-only", "--", &dir])?.is_empty(),
            "This song already has staged changes. Commit or unstage them first."
        );
        if !git(repo, &["ls-files", "--", &metadata])?.is_empty() {
            let previous: std::collections::BTreeMap<String, String> =
                serde_json::from_str(&git(repo, &["show", &format!("HEAD:{metadata}")])?)?;
            let incoming = Store(snapshot.join("song.vibe-versions"));
            let refs = incoming.refs()?;
            for (name, old) in previous {
                if name == "HEAD" {
                    continue;
                }
                let Some(new) = refs.get(&name) else {
                    ensure!(
                        self.status()?
                            .deleted
                            .keys()
                            .any(|k| k.ends_with(&format!("/{name}"))),
                        "The backup has another version or tag. Merge it before saving."
                    );
                    continue;
                };
                ensure!(
                    new == &old
                        || incoming
                            .ancestor(old.clone(), new.clone())
                            .is_ok_and(|h| h == old),
                    "The backup has different changes on {name}. Merge them before saving."
                );
            }
        }
        let staged = stage.join(&dir);
        fs::rename(snapshot, &staged)?;
        let mut paths = Vec::new();
        inventory(&staged, &mut paths)?;
        let mut spec = String::new();
        for file in &paths {
            let relative = file.strip_prefix(&staged)?;
            let target = dest.join(relative);
            for parent in target.ancestors().take_while(|p| *p != repo) {
                ensure!(!parent.is_symlink(), "Unexpected link in Git destination");
            }
            spec.push_str(&format!(
                "{dir}/{}\n",
                relative.to_string_lossy().replace('\\', "/")
            ));
        }
        let list = stage.join("paths");
        fs::write(&list, spec)?;
        // Build the commit from the snapshot. In particular a checkout may be
        // the open song: never overwrite live refs or an autosave in progress.
        let from_snapshot = |args: &[&str]| {
            let mut command = vec!["--git-dir=../.git", "--work-tree=."];
            command.extend_from_slice(args);
            git(stage, &command)
        };
        let spec = "--pathspec-from-file=paths";
        from_snapshot(&["add", "--force", spec])?;
        if from_snapshot(&["diff", "--cached", "--name-only", "--", &dir])?.is_empty() {
            return Ok("Git · No changes to save".into());
        }
        let message = format!("Save {}", name.replace(['\r', '\n'], " "));
        let mut args = Vec::new();
        if git(repo, &["var", "GIT_AUTHOR_IDENT"]).is_err() {
            args.extend(["-c", "user.name=Vibe", "-c", "user.email=vibe@localhost"]);
        }
        args.extend(["commit", "--only", "-q", "-m", &message, spec]);
        if let Err(error) = from_snapshot(&args) {
            // This song's index was clean before adding the snapshot.
            git(repo, &["reset", "-q", "--", &dir])?;
            return Err(error);
        }
        for file in paths {
            let relative = file.strip_prefix(&staged)?;
            let target = dest.join(relative);
            if in_place
                && (relative.starts_with("song.vibe-versions")
                    || relative == Path::new("song.vibe"))
            {
                continue;
            }
            fs::create_dir_all(target.parent().unwrap())?;
            fs::rename(&file, &target)?;
        }
        let head = git(repo, &["rev-parse", "--short", "HEAD"])?;
        Ok(format!("Saved locally · {dir} · {head}"))
    }
}

fn inventory(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            inventory(&entry.path(), paths)?;
        } else {
            ensure!(
                entry.metadata()?.len() <= 100 * 1024 * 1024,
                "A project file exceeds 100 MiB. Use Git LFS manually for this song."
            );
            paths.push(entry.path());
        }
    }
    Ok(())
}

#[test]
fn git_export_is_per_song_and_reopens_with_history() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let repo = repository(tmp.path())?;
    let store = Store(tmp.path().join("source"));
    let mut song = Project::demo();
    song.name = "A / B".into();
    let (base, _) = store.record(&song, Author::Musician, "First".into())?;
    store.change("branch", "Aside", "Main")?;
    store.save_git(&repo, &song)?;
    let dir = song_directory(&repo, &song.name, &base)?;
    fs::write(repo.join("unrelated"), "not part of the song")?;
    git(&repo, &["add", "unrelated"])?;
    song.name = "Renamed".into();
    song.bpm = 122.;
    store.save_git(tmp.path(), &song)?;
    assert!(store.save_git(&repo, &song)?.contains("No changes"));
    let second = Store(tmp.path().join("other"));
    second.save_git(&repo, &song)?;
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"])?, "3");
    assert_eq!(
        git(&repo, &["diff", "--cached", "--name-only"])?,
        "unrelated"
    );
    let copy = tmp.path().join("cloned");
    git(tmp.path(), &["clone", "-q", "vibeprojects", "cloned"])?;
    let dest = copy.join(&dir);
    assert_eq!(crate::files::load(&dest.join("song.vibe"))?.0, song);
    let backup = Store(dest.join("song.vibe-versions"));
    assert_eq!(backup.restore(&base)?.name, "A / B");
    assert_eq!(backup.status()?.branches["Aside"], base);
    assert!(!copy.join("unrelated").exists());
    // An older second workspace must never overwrite an advanced branch.
    let stale = Store(tmp.path().join("stale"));
    relocate(&backup.0, &stale.0, false)?;
    let mut newer = song.clone();
    newer.bpm = 95.;
    backup.save_git(&copy, &newer)?;
    assert!(stale.save_git(&copy, &song).is_err());
    // Opening the checkout and saving again must leave local recovery refs intact.
    backup.change("delete", "Aside", "")?;
    backup.save_git(&copy, &song)?;
    assert!(!backup.status()?.deleted.is_empty());
    assert!(
        !git(
            &copy,
            &[
                "show",
                &format!("HEAD:{dir}/song.vibe-versions/versions.json")
            ]
        )?
        .contains("deleted/")
    );
    fs::write(repo.join(&dir).join("history.json"), "work in progress")?;
    assert!(store.save_git(&repo, &song).is_err());
    assert_eq!(
        fs::read_to_string(repo.join(dir).join("history.json"))?,
        "work in progress"
    );
    Ok(())
}
