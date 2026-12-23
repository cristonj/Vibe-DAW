//! Automatic local saves and recovery. The worker owns all disk I/O and
//! snapshots share samples and note data with the editor. A new manifest is
//! committed only after every referenced recovery file is durable.
use super::*;
use anyhow::{Context as _, ensure};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, thread};

const PERIOD: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Window {
    version: u8,
    active: usize,
    tabs: Vec<Tab>,
    #[serde(default)]
    layouts: std::collections::VecDeque<(ProjectKey, Floating)>,
    panes: panes::Panes,
    producer: bool,
    browser: bool,
    filter: usize,
    search: String,
    #[serde(skip)]
    warning: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Tab {
    #[serde(default)]
    history_id: String,
    #[serde(skip)]
    written: bool,
    #[serde(skip)]
    promoted: bool,
    id: u64,
    copy: u64,
    path: Option<PathBuf>,
    key: Option<ProjectKey>,
    cloud: projects::Binding,
    dirty: bool,
    beat: f32,
    track: usize,
    clip: Option<usize>,
    #[serde(default)]
    picked: Picked,
    note: Option<usize>,
    cue: usize,
    #[serde(default)]
    floating: Option<Floating>,
    dock: Dock,
    lane: crate::automation::LaneEditor,
    snap: crate::editor::Snap,
    zoom: f32,
    pitch_top: i32,
    velocity: f32,
    length: f32,
    roll_focus: bool,
    #[serde(skip)]
    song: Project,
    #[serde(skip)]
    original: Option<Project>,
    #[serde(skip)]
    has_chat: bool,
    #[serde(skip)]
    conflict: bool,
    #[serde(skip)]
    stamp: Option<Stamp>,
    #[serde(skip)]
    previous: Option<PathBuf>,
}

impl Window {
    fn snapshot(s: &Studio) -> Self {
        let w = &s.workspace;
        macro_rules! tab {
            ($s:expr, $id:expr, $mem:expr, $cloud:expr) => {{
                let s = $s;
                Tab {
                    history_id: s.history.versions.uuid.clone(),
                    written: false,
                    promoted: false,
                    id: $id,
                    copy: 0,
                    path: s.path.clone(),
                    previous: s.path.clone(),
                    original: None,
                    key: $mem.key.clone(),
                    stamp: $mem.stamp.clone(),
                    cloud: $cloud,
                    dirty: s.dirty,
                    beat: s.beat,
                    track: s.track,
                    clip: s.clip,
                    picked: s.picked,
                    note: s.note,
                    cue: s.selected_cue,
                    floating: Some(s.floating),
                    dock: s.dock,
                    lane: s.lane.clone(),
                    snap: s.snap,
                    zoom: s.zoom,
                    pitch_top: s.pitch_top,
                    velocity: s.velocity,
                    length: s.length,
                    roll_focus: s.roll_focus,
                    song: s.project.clone(),
                    has_chat: s.producer.has_content(),
                    conflict: false,
                }
            }};
        }
        let mut tabs: Vec<_> = w
            .parked
            .iter()
            .map(|p| tab!(p, p.id, p.memory, p.cloud.clone()))
            .collect();
        tabs.insert(w.active, tab!(s, w.id, w.memory, s.projects.binding()));
        Self {
            version: 1,
            active: w.active,
            tabs,
            layouts: w.layouts.clone(),
            panes: s.panes,
            producer: s.show_producer,
            browser: w.browser,
            filter: w.sidebar.filter,
            search: w.sidebar.query.clone(),
            warning: None,
        }
    }

    fn restore(self, s: &mut Studio) -> Result<()> {
        ensure!(
            self.version == 1 && self.active < self.tabs.len(),
            "Invalid workspace"
        );
        let mut tabs = Vec::new();
        let mut next = 1;
        for t in self.tabs {
            ensure!(
                t.cloud.valid() && t.id < u64::MAX - 1,
                "Invalid workspace tab"
            );
            next = next.max(t.id + 1);
            let mut p = Session::new(t.id, t.song, t.path, s.producer.fresh());
            if p.path.is_none() {
                p.history.versions.reopen(t.history_id)
            }
            if let Some(layout) = t.floating {
                p.floating = layout;
            }
            p.dirty = t.dirty;
            if p.dirty {
                p.baseline = None
            }
            p.cloud = t.cloud;
            p.memory.stamp = t.stamp;
            if let Some(k) = t.key {
                p.memory.loading = Some(s.workspace.store.load(k.clone()));
                p.memory.key = Some(k);
            }
            p.beat = t.beat.clamp(0., MAX_BEATS);
            p.track = t.track.min(p.project.tracks.len().saturating_sub(1));
            p.clip = t.clip.filter(|&i| {
                p.project
                    .tracks
                    .get(p.track)
                    .is_some_and(|t| i < t.clips.len())
            });
            p.picked = t.picked;
            p.note = t.note.filter(|&i| {
                p.clip
                    .is_some_and(|j| i < p.project.tracks[p.track].clips[j].notes.len())
            });
            p.selected_cue = t.cue.min(p.project.cues.len().saturating_sub(1));
            p.dock = t.dock;
            p.lane = t.lane;
            p.snap = t.snap;
            p.zoom = t.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
            p.pitch_top = t.pitch_top.clamp(0, 127);
            p.velocity = t.velocity.clamp(0., 1.);
            p.length = t.length.clamp(0.001, MAX_BEATS);
            p.roll_focus = t.roll_focus;
            tabs.push(p);
        }
        let mut active = tabs.remove(self.active);
        active.exchange(s);
        s.workspace.active = self.active;
        s.workspace.next_id = next;
        s.workspace.parked = tabs;
        s.workspace.layouts = self.layouts;
        s.workspace.browser = self.browser;
        s.workspace.sidebar.filter = self.filter.min(3);
        s.workspace.sidebar.query = self.search;
        s.show_producer = self.producer;
        s.panes = self.panes;
        if self.warning.is_some() {
            s.error = self.warning;
        }
        Ok(())
    }
}

pub(in crate::studio) use crate::files::FileStamp as Stamp;
pub(in crate::studio) fn stamp(p: &Path) -> Option<Stamp> {
    Stamp::from_metadata(&fs::metadata(p).ok()?).ok()
}
fn valid_file(p: &Path) -> bool {
    p.is_absolute()
        && p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vibe"))
}
fn private(path: &Path) -> Result<()> {
    let mut d = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut d, 0o700);
    d.recursive(true).create(path)?;
    Ok(())
}
fn copy_path(root: &Path, id: u64) -> PathBuf {
    root.join(format!("open-{id:016x}.vibe"))
}
fn token() -> Result<u64> {
    getrandom::u64().map_err(|_| anyhow::anyhow!("Could not create project ID"))
}

struct Last {
    project: Project,
    copy: u64,
}
struct Disk {
    audio: files::SaveCache,
    root: PathBuf,
    library: PathBuf,
    _guard: fs::File,
    last: HashMap<u64, Last>,
    committed: Vec<u8>,
    stale: Vec<u64>,
}
impl Disk {
    fn open(root: PathBuf, library: PathBuf) -> Result<Self> {
        private(&root)?;
        let guard = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(root.join("lock"))?;
        guard
            .try_lock()
            .context("Another Vibe window owns this workspace")?;
        Ok(Self {
            root,
            library,
            _guard: guard,
            audio: Default::default(),
            last: HashMap::new(),
            committed: vec![],
            stale: vec![],
        })
    }
    fn read(&mut self) -> Result<Option<Window>> {
        let manifest = self.root.join("workspace.json");
        if !manifest.try_exists()? {
            return Ok(None);
        }
        let data = files::read_limited(&manifest, 16 * 1024 * 1024)?;
        let mut w: Window = serde_json::from_slice(&data)?;
        ensure!(
            w.version == 1 && w.active < w.tabs.len(),
            "Unsupported workspace"
        );
        let mut unreadable = Vec::new();
        for (index, t) in w.tabs.iter_mut().enumerate() {
            ensure!(
                t.cloud.valid() && !self.last.contains_key(&t.id),
                "Invalid saved tab"
            );
            if let Some(p) = &t.path {
                ensure!(valid_file(p), "Invalid project path")
            }
            t.stamp = t.path.as_deref().and_then(stamp);
            let disk = t
                .path
                .as_deref()
                .and_then(|p| files::load(p).ok())
                .filter(|(_, old)| !*old);
            if let Some((song, _)) = disk {
                // Always refresh the recovery copy from a reopened local file.
                // Its contents may have been edited by another application.
                t.song = song;
                self.stale.push(t.copy);
            } else {
                if t.path.take().is_some() {
                    t.dirty = true;
                    t.stamp = None;
                }
                let Ok((song, _)) = files::load(&copy_path(&self.root, t.copy)) else {
                    unreadable.push(index);
                    continue;
                };
                t.song = song;
                self.last.insert(
                    t.id,
                    Last {
                        project: t.song.clone(),
                        copy: t.copy,
                    },
                );
            }
        }
        if !unreadable.is_empty() {
            ensure!(
                unreadable.len() < w.tabs.len(),
                "Could not read any open project or recovery file"
            );
            // Preserve the exact mapping for repair. Do not schedule missing or
            // unreadable files for cleanup when the healthy tabs next save.
            let backup = self.root.join(format!("damaged-{:016x}.json", token()?));
            fs::copy(&manifest, &backup)?;
            w.warning = Some(format!(
                "Could not reopen {} project(s). The other tabs are safe. Original workspace details are in {}.",
                unreadable.len(),
                backup.display()
            ));
            for index in unreadable.into_iter().rev() {
                w.tabs.remove(index);
                if index < w.active {
                    w.active -= 1;
                }
            }
            w.active = w.active.min(w.tabs.len() - 1);
        }
        self.committed = data;
        Ok(Some(w))
    }

    fn stem(song: &Project) -> String {
        let name: String = song
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
            .take(60)
            .collect();
        let name = if name.trim().is_empty() {
            "Untitled"
        } else {
            name.trim()
        };
        name.to_owned()
    }

    // Only promote placeholders minted by autosave. Never rewrite a named file,
    // a user-selected folder, or a project that changed on disk.
    fn titled_path(&self, t: &Tab) -> Option<PathBuf> {
        let path = t.path.as_ref()?;
        if path.parent()? != self.library || t.stamp.is_none() {
            return None;
        }
        let (old, id) = path.file_stem()?.to_str()?.rsplit_once(" - ")?;
        let placeholder = |s: &str| {
            s == "Untitled"
                || s.strip_prefix("Untitled ")
                    .is_some_and(|n| n.parse::<u32>().is_ok())
        };
        if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || !placeholder(old) {
            return None;
        }
        let title = Self::stem(&t.song);
        if placeholder(&title) {
            return None;
        }
        let new = self.library.join(format!("{title} - {id}.vibe"));
        if new.try_exists().ok()?
            || new.with_extension("vibe-versions").try_exists().ok()?
            || !fs::symlink_metadata(path).ok()?.is_file()
            || stamp(path) != t.stamp
        {
            return None;
        }
        Some(new)
    }
    fn new_path(&self, song: &Project) -> Result<PathBuf> {
        private(&self.library)?;
        let name = Self::stem(song);
        let path = self
            .library
            .join(format!("{name} - {:08x}.vibe", token()? as u32));
        ensure!(!path.try_exists()?, "Project name in use");
        Ok(path)
    }

    fn write(&mut self, mut w: Window) -> Result<Window> {
        let mut next = HashMap::new();
        for t in &mut w.tabs {
            let prev = self.last.get(&t.id);
            let local = !matches!(t.key, Some(ProjectKey::Cloud { .. }));
            let title = if local { self.titled_path(t) } else { None };
            let write = local && (title.is_some() || t.dirty || (t.path.is_none() && t.has_chat));
            let unchanged = prev.filter(|v| v.project == t.song);
            if write {
                let before = t.song.clone();
                if files::optimize_samples(&mut t.song) {
                    t.original = Some(before);
                }
            }
            let image = (write || unchanged.is_none())
                .then(|| self.audio.prepare(&t.song))
                .transpose()?;
            if write {
                t.conflict = t
                    .path
                    .as_ref()
                    .is_some_and(|path| t.stamp.is_none() || stamp(path) != t.stamp);
                if t.path.is_none() || t.conflict {
                    t.path = Some(self.new_path(&t.song)?);
                    t.stamp = None;
                }
                if let Some(next) = title.filter(|_| !t.conflict) {
                    t.path = Some(next);
                    t.promoted = true;
                }
                let p = t.path.as_deref().unwrap();
                ensure!(valid_file(p), "Invalid save path");
                let backup_dir =
                    (t.original.is_some() && !t.conflict).then_some(self.root.as_path());
                files::save_with_backup(image.as_ref().unwrap(), &t.song, p, backup_dir, || {
                    ensure!(
                        if t.promoted {
                            !p.try_exists()? && t.previous.as_deref().and_then(stamp) == t.stamp
                        } else {
                            stamp(p) == t.stamp
                        },
                        "File changed during save. Keeping both versions"
                    );
                    Ok(())
                })?;
                t.stamp = stamp(p);
                t.written = true;
                t.key = Some(ProjectKey::local(p));
                t.dirty = false;
            }
            t.copy = if let Some(old) = unchanged {
                old.copy
            } else {
                let n = token()?;
                image
                    .as_ref()
                    .unwrap()
                    .write(&copy_path(&self.root, n), || Ok(()))?;
                n
            };
            next.insert(
                t.id,
                Last {
                    project: t.song.clone(),
                    copy: t.copy,
                },
            );
        }
        let bytes = serde_json::to_vec(&w)?;
        if self.committed != bytes {
            files::atomic(&self.root.join("workspace.json"), |out| {
                use std::io::Write;
                out.write_all(&bytes)?;
                Ok(())
            })?;
            self.committed = bytes;
        }
        for (id, v) in &self.last {
            if next.get(id).is_none_or(|n| n.copy != v.copy) {
                let _ = fs::remove_file(copy_path(&self.root, v.copy));
            }
        }
        for id in self.stale.drain(..) {
            let _ = fs::remove_file(copy_path(&self.root, id));
        }
        self.last = next;
        Ok(w)
    }
}

type Reply = Result<Option<Window>>;
struct Writer {
    send: mpsc::Sender<Window>,
    recv: Receiver<Reply>,
    loading: bool,
    busy: bool,
    next: Instant,
}
#[derive(Default)]
pub(super) struct Recovery {
    writer: Option<Writer>,
    open: Option<PathBuf>,
    barrier: Option<(u64, Action)>,
    ready: bool,
}

impl Recovery {
    /// A close or save waits here until the recovery copies are written.
    pub(super) fn waiting(&self) -> bool {
        self.barrier.is_some()
    }
}
impl Writer {
    fn new(root: PathBuf, library: PathBuf) -> Result<Self> {
        let (send, inbox) = mpsc::channel::<Window>();
        let (out, recv) = mpsc::channel::<Reply>();
        thread::Builder::new()
            .name("vibe-autosave".into())
            .spawn(move || {
                let mut disk = match Disk::open(root, library) {
                    Ok(d) => d,
                    Err(e) => {
                        let _ = out.send(Err(e));
                        return;
                    }
                };
                let first = disk.read();
                let failed = first.is_err();
                if out.send(first).is_err() || failed {
                    return;
                }
                while let Ok(window) = inbox.recv() {
                    if out.send(disk.write(window).map(Some)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            recv,
            loading: true,
            busy: false,
            next: Instant::now() + PERIOD,
        })
    }
}

impl Studio {
    pub(in crate::studio) fn start_workspace(&mut self, file: Option<PathBuf>) {
        if cfg!(test) || self.capture.is_some() {
            return;
        }
        if let Some(home) = std::env::home_dir() {
            match Writer::new(
                home.join(".vibe/workspace"),
                home.join("Music/Vibe Projects"),
            ) {
                Ok(w) => {
                    self.workspace.recovery.writer = Some(w);
                    self.workspace.recovery.open = file;
                    return;
                }
                Err(e) => self.error = Some(format!("Could not start automatic saves. {e}")),
            }
        }
        if let Some(p) = file {
            self.open(&p)
        }
    }
    pub(in crate::studio) fn loading_workspace(&mut self, ctx: &egui::Context) -> bool {
        let Some(w) = self
            .workspace
            .recovery
            .writer
            .as_mut()
            .filter(|w| w.loading)
        else {
            return false;
        };
        let result = match w.recv.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(20));
                CentralPanel::default()
                    .frame(frame(BASE, 16, 16))
                    .show(ctx, |ui| {
                        self.wordmark.loading(ui);
                    });
                return true;
            }
            Err(_) => Err(anyhow::anyhow!("Workspace reader stopped")),
            Ok(r) => r,
        };
        w.loading = false;
        if let Err(e) =
            result.and_then(|window| window.map_or(Ok(()), |window| window.restore(self)))
        {
            self.workspace.recovery.writer = None;
            self.error = Some(format!(
                "Could not reopen the workspace. Automatic saves are paused to preserve it. {e:#}"
            ));
        }
        if let Some(path) = self.workspace.recovery.open.take() {
            self.open(&path)
        }
        false
    }
    pub(in crate::studio) fn disk_stamp(&self) -> Option<Stamp> {
        self.workspace.memory.stamp.clone()
    }
    pub(in crate::studio) fn note_disk_stamp(&mut self, stamp: Option<Stamp>) {
        self.workspace.memory.stamp = stamp;
    }
    /// An automatic save is being written right now.
    pub(in crate::studio) fn autosave_busy(&self) -> bool {
        let writer = self.workspace.recovery.writer.as_ref();
        writer.is_some_and(|w| w.busy)
    }
    pub(in crate::studio) fn autosaving(&self) -> bool {
        self.workspace.recovery.writer.is_some()
    }
    fn accept_saved(&mut self, state: Window) {
        for t in state.tabs {
            let Some(path) = t.path else { continue };
            let key = ProjectKey::local(&path);
            let w = &mut self.workspace;
            let (project, base, dirty, dest, memory, status, history) = if w.id == t.id {
                (
                    &mut self.project,
                    &mut self.baseline,
                    &mut self.dirty,
                    &mut self.path,
                    &mut w.memory,
                    &mut self.status,
                    &mut self.history,
                )
            } else if let Some(p) = w.parked.iter_mut().find(|p| p.id == t.id) {
                (
                    &mut p.project,
                    &mut p.baseline,
                    &mut p.dirty,
                    &mut p.path,
                    &mut p.memory,
                    &mut p.status,
                    &mut p.history,
                )
            } else {
                continue;
            };
            // A Save As or a new cloud binding may have won the race.
            if matches!(memory.key, Some(ProjectKey::Cloud { .. })) || *dest != t.previous {
                continue;
            }
            if let Some(original) = t.original {
                files::adopt_optimized(project, &original, &t.song);
            }
            if t.written {
                if t.promoted
                    && let Some(old) = &t.previous
                {
                    self.projects.recent.forget(old);
                    let expected = memory.stamp.clone();
                    let original = old;
                    let old = old.clone();
                    history.versions.promote(original, &path, &t.song, move || {
                        if stamp(&old) == expected
                            && let Some(home) = std::env::home_dir()
                        {
                            let backup = home.join(".vibe/workspace/originals");
                            if let Some(name) = old.file_name()
                                && private(&backup).is_ok()
                                && !backup.join(name).exists()
                            {
                                let _ = fs::rename(&old, backup.join(name));
                            }
                        }
                    });
                } else {
                    history.versions.saved(&path, &t.song)
                }
            }
            if dest.as_ref() != Some(&path) {
                self.projects.recent.remember(&path);
                memory.key = Some(key);
                memory.mark();
                *dest = Some(path);
                if t.conflict {
                    *status =
                        "File changed outside Vibe · saved your version as a new project".into();
                }
            }
            memory.stamp = t.stamp;
            if !t.dirty && (*dirty || *project != t.song) {
                *dirty = *project != t.song;
                *base = Some(t.song);
            }
        }
    }
    pub(in crate::studio) fn wait_for_save(&mut self, ctx: &egui::Context, action: Action) -> bool {
        if !matches!(
            action,
            Action::Save | Action::SaveAs | Action::CloseProject | Action::Close
        ) || !self.autosaving()
        {
            return false;
        }
        let id = self.workspace.id;
        let rec = &mut self.workspace.recovery;
        if rec.barrier.is_some() {
            return true;
        }
        if std::mem::take(&mut rec.ready) {
            let pending = (0..self.project_count()).any(|n| {
                if matches!(action, Action::CloseProject) && n != self.project_index() {
                    return false;
                }
                let key = if n == self.project_index() {
                    &self.workspace.memory.key
                } else {
                    &self.workspace.parked[self.workspace.offset(n)].memory.key
                };
                !matches!(key, Some(ProjectKey::Cloud { .. })) && self.project_at(n).2
            });
            if !pending {
                return false;
            }
        }
        let rec = &mut self.workspace.recovery;
        if rec.barrier.is_none() {
            rec.barrier = Some((id, action));
            ctx.request_repaint();
        }
        true
    }
    fn finish_save(&mut self) -> Result<()> {
        let Some(w) = self.workspace.recovery.writer.as_mut().filter(|w| w.busy) else {
            return Ok(());
        };
        let result = match w.recv.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => {
                self.workspace.recovery = Recovery::default();
                anyhow::bail!("Save worker stopped. Use Save As to keep a copy.")
            }
        };
        w.busy = false;
        if let Some(saved) = result? {
            self.accept_saved(saved)
        }
        Ok(())
    }
    pub(in crate::studio) fn autosave(&mut self, ctx: &egui::Context) -> Result<()> {
        if !self.autosaving() {
            return Ok(());
        }
        if let Err(e) = self.finish_save() {
            self.workspace.recovery = Recovery::default();
            return Err(e);
        }
        let rec = &mut self.workspace.recovery;
        let w = rec.writer.as_ref().unwrap();
        if w.busy {
            ctx.request_repaint_after(Duration::from_millis(50));
            return Ok(());
        }
        if rec.ready
            && let Some((id, action)) = rec.barrier.take()
        {
            if id == self.workspace.id && self.action.is_none() {
                self.queue(action);
            } else {
                self.workspace.recovery.ready = false;
            }
            ctx.request_repaint();
            return Ok(());
        }
        let flush = rec.barrier.is_some();
        if !flush {
            let left = w.next.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                ctx.request_repaint_after(left);
                return Ok(());
            }
            if self.file_job.is_some()
                || self.recording.open
                || ctx.input(|i| i.pointer.primary_down())
            {
                ctx.request_repaint_after(Duration::from_millis(240));
                return Ok(());
            }
        }
        let snap = Window::snapshot(self);
        let w = self.workspace.recovery.writer.as_mut().unwrap();
        w.next = Instant::now() + PERIOD;
        w.send
            .send(snap)
            .map_err(|_| anyhow::anyhow!("Automatic saves stopped"))?;
        w.busy = true;
        if flush {
            self.workspace.recovery.ready = true;
        }
        ctx.request_repaint_after(Duration::from_millis(if flush { 16 } else { 100 }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn studio() -> Studio {
        Studio::new(&eframe::CreationContext::_new_kittest(Context::default()))
    }
    fn disk(tmp: &tempfile::TempDir) -> Result<Disk> {
        Disk::open(tmp.path().join("workspace"), tmp.path().join("music"))
    }
    #[test]
    fn only_autosaved_placeholders_follow_a_title() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut disk = disk(&tmp)?;
        let mut app = studio();
        app.project.name = "Untitled 2".into();
        app.changed();
        app.accept_saved(disk.write(Window::snapshot(&app))?);
        let old = app.path.clone().unwrap();
        let mut snap = Window::snapshot(&app);
        let t = &mut snap.tabs[0];
        t.song.name = "Leave / the Dent".into();
        let next = disk.titled_path(t).unwrap();
        assert!(next.starts_with(&disk.library));
        assert!(
            next.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Leave  the Dent - ")
        );
        fs::write(&next, "other")?;
        assert!(disk.titled_path(t).is_none());
        fs::remove_file(&next)?;
        let state = disk.write(snap)?;
        assert_eq!(state.tabs[0].path.as_ref(), Some(&next));
        assert_eq!(files::load(&next)?.0.name, "Leave / the Dent");
        assert!(old.exists()); // retired only after history and manifest succeed
        assert!(disk.titled_path(&state.tabs[0]).is_none());
        Ok(())
    }

    #[test]
    fn opening_a_closed_song_restores_its_panels_after_restart() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("keys.vibe");
        let mut app = studio();
        app.workspace_action(Action::New);
        app.bind_threads(ProjectKey::local(&path), false);
        app.floating.master.open = true;
        app.floating.master.pinned = true;
        app.close_project();
        disk(&tmp)?.write(Window::snapshot(&app))?;
        let mut next = studio();
        disk(&tmp)?.read()?.unwrap().restore(&mut next)?;
        assert!(!next.floating.master.open);
        next.open_project(Project::default(), Some(path));
        assert!(next.floating.master.open && next.floating.master.pinned);
        Ok(())
    }
    #[test]
    fn recovery_round_trip_keeps_tab_order_focus_layout_and_empty_songs() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = studio();
        app.workspace_action(Action::New);
        app.project.bpm = 122.;
        app.changed();
        app.beat = 9.5;
        app.zoom = 2.;
        app.dock = Dock::Cues;
        app.floating.lyrics.open = true;
        app.floating.lyrics.pinned = true;
        app.floating.lyrics.collapsed = true;
        app.floating.lyrics.position = Some([123., 34.]);
        app.floating.lyrics.size = Some([345., 240.]);
        app.workspace_action(Action::New);
        app.switch_project(1);
        app.show_producer = false;
        app.panes.track_width = Some(216.);
        app.panes.collapsed = true;
        let mut local = disk(&tmp)?;
        assert!(disk(&tmp).is_err());
        app.accept_saved(local.write(Window::snapshot(&app))?);
        let path = app.path.clone().unwrap();
        assert!(!app.dirty && path.is_file());
        assert_eq!(files::load(&path)?.0.bpm, 122.);
        drop(local);
        let mut reopened = studio();
        disk(&tmp)?.read()?.unwrap().restore(&mut reopened)?;
        assert_eq!(reopened.project_count(), 3);
        assert_eq!(reopened.project_index(), 1);
        assert_eq!(reopened.project.bpm, 122.);
        assert_eq!(reopened.beat, 9.5);
        assert_eq!(reopened.zoom, 2.);
        let lyrics = reopened.floating.lyrics;
        assert!(lyrics.open && lyrics.pinned && lyrics.collapsed);
        assert_eq!(lyrics.position, Some([123., 34.]));
        assert_eq!(lyrics.size, Some([345., 240.]));
        assert!(reopened.dock == Dock::Cues && !reopened.show_producer);
        assert!(reopened.panes.collapsed && reopened.panes.track_width == Some(216.));
        assert_eq!(reopened.path, Some(path));
        reopened.switch_project(2);
        assert!(!reopened.floating.lyrics.open);
        assert!(reopened.project.tracks.is_empty());
        Ok(())
    }
    #[test]
    fn autosave_acknowledges_the_written_snapshot_even_after_undo() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut local = disk(&tmp)?;
        let mut app = studio();
        app.project.bpm = 108.;
        app.changed();
        app.accept_saved(local.write(Window::snapshot(&app))?);
        let file = app.path.clone().unwrap();
        app.project.bpm = 150.;
        app.changed();
        let in_flight = local.write(Window::snapshot(&app))?;
        app.project.bpm = 108.;
        app.changed();
        assert!(!app.dirty);
        app.accept_saved(in_flight);
        assert!(app.dirty);
        app.accept_saved(local.write(Window::snapshot(&app))?);
        assert_eq!(files::load(&file)?.0.bpm, 108.);
        assert!(!app.dirty);
        Ok(())
    }
    #[test]
    fn external_writes_cannot_be_clobbered_by_a_first_save_or_late_ack() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut local = disk(&tmp)?;
        let path = tmp.path().join("Original.vibe");
        let mut app = studio();
        files::save(&app.project, &path)?;
        app.path = Some(path.clone());
        app.note_disk_stamp(stamp(&path));
        app.project.bpm = 145.;
        app.changed();
        let external = Project {
            name: "Newer external copy".into(),
            ..Default::default()
        };
        files::save(&external, &path)?;
        let update = local.write(Window::snapshot(&app))?;
        assert!(update.tabs[0].conflict);
        assert_ne!(update.tabs[0].path.as_ref(), Some(&path));
        let new_path = tmp.path().join("New destination.vibe");
        app.path = Some(new_path.clone());
        app.accept_saved(update);
        assert_eq!(app.path, Some(new_path));
        assert_eq!(files::load(&path)?.0.name, external.name);
        Ok(())
    }
    #[test]
    fn a_broken_copy_does_not_prevent_other_tabs_from_reopening() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = studio();
        app.workspace_action(Action::New);
        app.workspace_action(Action::New);
        let mut d = disk(&tmp)?;
        let state = d.write(Window::snapshot(&app))?;
        let missing = copy_path(&d.root, state.tabs[0].copy);
        fs::write(&missing, b"damaged")?;
        drop(d);
        let mut d = disk(&tmp)?;
        let mut reopened = studio();
        d.read()?.unwrap().restore(&mut reopened)?;
        assert_eq!(reopened.project_index(), 1);
        assert_eq!(reopened.project_count(), 2);
        assert_eq!(reopened.project.name, app.project.name);
        assert!(reopened.error.is_some());
        d.write(Window::snapshot(&reopened))?;
        assert!(missing.exists());
        Ok(())
    }
    #[test]
    fn updated_file_can_be_recovered_after_it_goes_missing() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = studio();
        app.project.bpm = 118.;
        app.changed();
        app.accept_saved(disk(&tmp)?.write(Window::snapshot(&app))?);
        let file = app.path.clone().unwrap();
        files::save(
            &Project {
                bpm: 172.,
                ..Default::default()
            },
            &file,
        )?;
        let mut w = disk(&tmp)?;
        let state = w.read()?.unwrap();
        assert_eq!(state.tabs[0].song.bpm, 172.);
        w.write(state)?;
        drop(w);
        fs::remove_file(file)?;
        let backup = disk(&tmp)?.read()?.unwrap();
        assert_eq!(backup.tabs[0].song.bpm, 172.);
        assert!(backup.tabs[0].path.is_none());
        Ok(())
    }
    #[test]
    #[ignore = "performance test, run separately in release mode"]
    fn autosaving_a_song_with_recordings() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut local = disk(&tmp)?;
        let mut app = studio();
        let frames = (0..48_000 * 180)
            .map(|i: i32| [(i % 977) as f32 / 977., (i % 613) as f32 / 613.])
            .collect();
        let audio = files::Sample::from_frames(frames, 48_000)?;
        files::add_sample(&mut app.project, "Vocal", audio, 0.)?;
        app.changed();
        for edit in 0..4 {
            app.project.tracks[0].volume_db = -(edit as f32);
            app.changed();
            let now = Instant::now();
            app.accept_saved(local.write(Window::snapshot(&app))?);
            println!(
                "Autosave {edit} with 3 minutes of audio: {:.2?}",
                now.elapsed()
            );
        }
        let size = |dir: &Path| -> u64 {
            fs::read_dir(dir)
                .map(|d| {
                    d.flatten()
                        .filter_map(|f| f.metadata().ok())
                        .map(|m| m.len())
                        .sum()
                })
                .unwrap_or(0)
        };
        println!(
            "{} MB of recovery files, {} MB song",
            size(&local.root) >> 20,
            size(&local.library) >> 20
        );
        Ok(())
    }
}
