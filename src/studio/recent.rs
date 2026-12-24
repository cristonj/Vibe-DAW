//! Recent files are local shortcuts. Never probe a project path while drawing the list.
use crate::files;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

const LIMIT: usize = 50;

struct Found {
    path: PathBuf,
    title: Option<String>,
    edited: Option<String>,
}

#[derive(Default)]
pub(super) struct Recent {
    paths: Vec<PathBuf>,
    pub(super) titles: std::collections::HashMap<PathBuf, String>,
    /// When each file was last written, ready to show.
    pub(super) edited: std::collections::HashMap<PathBuf, String>,
    lookup: Option<mpsc::Receiver<Found>>,
    pub(super) refreshed: bool,
    send: Option<mpsc::Sender<Vec<PathBuf>>>,
    worker: Option<thread::JoinHandle<()>>,
}

fn valid(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some_and(|s| !s.contains('\0'))
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vibe"))
}

fn save(file: &Path, paths: &[PathBuf]) -> anyhow::Result<()> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    dir.recursive(true).create(file.parent().unwrap())?;
    files::atomic(file, |writer| Ok(serde_json::to_writer(writer, paths)?))
}

// Native saves put project.name first. Decode only that JSON string, even
// when the remainder contains hundreds of megabytes of embedded recordings.
fn saved_title(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut header = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut header)
        .ok()?;
    let marker = br#""project":{"name":"#;
    let start = header.windows(marker.len()).position(|w| w == marker)? + marker.len();
    serde_json::Deserializer::from_slice(&header[start..])
        .into_iter::<String>()
        .next()?
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// New songs are saved as "Name - 82307770". Nobody needs to read the code.
pub(super) fn spoken(stem: &str) -> &str {
    match stem.rsplit_once(" - ") {
        Some((name, code)) if code.len() == 8 && code.bytes().all(|b| b.is_ascii_hexdigit()) => {
            name
        }
        _ => stem,
    }
}

impl Recent {
    /// The title inside the song once it was read, else the file's name.
    pub(super) fn name<'a>(&'a self, path: &'a Path) -> &'a str {
        self.titles
            .get(path)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| path.file_stem()?.to_str().map(spoken))
            .unwrap_or("Project")
    }
    /// When it was last saved, such as "today, 4:50 PM".
    pub(super) fn edited(&self, path: &Path) -> Option<String> {
        self.edited.get(path).cloned()
    }
    pub(super) fn refresh_titles(&mut self, ctx: &eframe::egui::Context) {
        if !self.refreshed && !self.paths.is_empty() {
            self.refreshed = true;
            let paths = self.paths.clone();
            let wake = ctx.clone();
            let (tx, rx) = mpsc::channel();
            self.lookup = Some(rx);
            thread::spawn(move || {
                for path in paths {
                    let edited = fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(crate::clock::written);
                    let title = saved_title(&path);
                    if tx
                        .send(Found {
                            path,
                            title,
                            edited,
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake.request_repaint();
                }
            });
        }
        if let Some(rx) = &self.lookup {
            for found in rx.try_iter() {
                if let Some(edited) = found.edited {
                    self.edited.insert(found.path.clone(), edited);
                }
                if let Some(title) = found.title {
                    self.titles.insert(found.path, title);
                }
            }
        }
        self.titles.retain(|path, _| self.paths.contains(path));
        self.edited.retain(|path, _| self.paths.contains(path));
    }

    pub(super) fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        std::env::home_dir()
            .map(|home| Self::open(home.join(".vibe/recent.json")))
            .unwrap_or_default()
    }

    fn open(file: PathBuf) -> Self {
        let saved = files::read_limited(&file, 1024 * 1024)
            .ok()
            .and_then(|data| serde_json::from_slice::<Vec<PathBuf>>(&data).ok())
            .unwrap_or_default();
        let mut recent = Self::default();
        for path in saved {
            if valid(&path) && !recent.paths.contains(&path) {
                recent.paths.push(path);
                if recent.paths.len() == LIMIT {
                    break;
                }
            }
        }

        // One writer preserves ordering, even when a file is forgotten immediately after opening.
        let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
        recent.send = Some(tx);
        recent.worker = Some(thread::spawn(move || {
            while let Ok(mut paths) = rx.recv() {
                for newer in rx.try_iter() {
                    paths = newer;
                }
                // A history write failure must not affect saving the actual project.
                let _ = save(&file, &paths);
            }
        }));
        recent
    }

    pub(super) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub(super) fn remember(&mut self, path: &Path) {
        if !valid(path) || self.paths.first().is_some_and(|p| p == path) {
            return;
        }
        self.paths.retain(|p| p != path);
        self.refreshed = false;
        self.paths.insert(0, path.to_owned());
        self.paths.truncate(LIMIT);
        self.persist();
    }

    pub(super) fn forget(&mut self, path: &Path) {
        if let Some(i) = self.paths.iter().position(|p| p == path) {
            self.paths.remove(i);
            self.persist();
        }
    }

    fn persist(&self) {
        if let Some(tx) = &self.send {
            let _ = tx.send(self.paths.clone());
        }
    }
}

impl Drop for Recent {
    fn drop(&mut self) {
        self.send.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_song_name_independently_of_filename() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Untitled - 5aa8f326.vibe");
        let song = crate::model::Project {
            name: r#"Leave "the" Dent"#.into(),
            ..Default::default()
        };
        files::save(&song, &file)?;
        assert_eq!(saved_title(&file), Some(song.name));
        Ok(())
    }

    #[test]
    fn finds_when_each_file_was_written_in_the_background() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("song.vibe");
        files::save(&crate::model::Project::default(), &file)?;
        let mut recent = Recent::default();
        recent.remember(&dir.path().join("missing.vibe"));
        recent.remember(&file);
        let ctx = eframe::egui::Context::default();
        for _ in 0..500 {
            recent.refresh_titles(&ctx);
            if !recent.edited.is_empty() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(recent.edited.len(), 1);
        assert!(recent.edited[&file].ends_with('M'));
        recent.forget(&file);
        recent.refresh_titles(&ctx);
        assert!(recent.edited.is_empty());
        Ok(())
    }

    #[test]
    fn remembers_latest_order_and_forgets_only_shortcuts() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join(".vibe/recent.json");
        let mut recent = Recent::open(file.clone());
        let project = |n| dir.path().join(format!("song{n}.VIBE"));
        for n in 0..=LIMIT {
            recent.remember(&project(n));
        }
        recent.remember(&project(1));
        assert_eq!(recent.paths().len(), LIMIT);
        assert_eq!(recent.paths()[0], project(1));
        assert!(!recent.paths().contains(&project(0)));
        fs::write(project(2), "unchanged")?;
        recent.forget(&project(2));
        let expected = recent.paths().to_vec();
        drop(recent);
        assert_eq!(Recent::open(file).paths(), expected);
        assert_eq!(fs::read_to_string(project(2))?, "unchanged");
        Ok(())
    }

    #[test]
    fn ignores_corrupt_history_and_non_project_paths() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("recent.json");
        fs::write(&file, "{")?;
        let mut recent = Recent::open(file);
        recent.remember(Path::new("relative.vibe"));
        recent.remember(&dir.path().join("secret.vibechat"));
        assert!(recent.paths().is_empty());
        Ok(())
    }
}
