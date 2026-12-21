//! See docs/versions.md, "Checkpoints" and "Interface". Each tab groups edits
//! into checkpoints. A single background queue serializes sidecar operations
//! across tabs, and drain waits for queued work at shutdown.
mod store;
use crate::model::Project;
use anyhow::{Result, ensure};
use eframe::egui::Context;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
use store::Store;
pub use store::{Author, Checkpoint};

const EDIT_IDLE: Duration = Duration::from_millis(700);
const COLLECTION_GRACE: Duration = Duration::from_secs(30 * 86_400);

type Task = Box<dyn FnOnce() + Send>;
fn submit(task: impl FnOnce() + Send + 'static) {
    static QUEUE: OnceLock<mpsc::Sender<Task>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Task>();
        std::thread::Builder::new()
            .name("Song history".into())
            .spawn(move || {
                for run in rx {
                    run()
                }
            })
            .expect("history writer");
        tx
    });
    let _ = queue.send(Box::new(task));
}
// Called only after the native event loop has returned and dropped every tab.
pub fn drain() {
    let (tx, rx) = mpsc::channel();
    submit(move || {
        let _ = tx.send(());
    });
    let _ = rx.recv();
}
type Row = (String, Checkpoint);
enum Event {
    Done,
    Loaded(Vec<Row>),
    Added(Row),
    Restored(Box<Project>, u64),
}
struct Burst {
    before: Project,
    after: Project,
    at: Instant,
}
/// Per-tab checkpoint state, including pending edits and asynchronous results.
pub struct Timeline {
    pub uuid: String,
    pub rows: Vec<Row>,
    pub open: bool,
    pub selected: Option<String>,
    pub proposal: Option<(Author, String)>,
    path: Option<PathBuf>,
    writer: Option<PathBuf>,
    ctx: Option<Context>,
    tx: mpsc::Sender<Result<Event>>,
    rx: mpsc::Receiver<Result<Event>>,
    pending: Option<Burst>,
    revision: u64,
}
impl Default for Timeline {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut id = [0; 16];
        getrandom::fill(&mut id).expect("random project ID");
        id[6] = (id[6] & 15) | 64;
        id[8] = (id[8] & 63) | 128;
        Self {
            uuid: format!("{:032x}", u128::from_be_bytes(id)),
            rows: vec![],
            open: false,
            selected: None,
            proposal: None,
            path: None,
            writer: None,
            ctx: None,
            tx,
            rx,
            pending: None,
            revision: 0,
        }
    }
}
impl Drop for Timeline {
    fn drop(&mut self) {
        self.flush()
    }
}
fn sidecar(p: &Path) -> PathBuf {
    p.with_extension("vibe-versions")
}
fn relocate(old: &Path, new: &Path, unsaved: bool) -> Result<()> {
    if !old.join("versions.json").try_exists()? {
        return Ok(());
    }
    ensure!(!new.try_exists()?, "Destination already has a history");
    if unsaved && fs::rename(old, new).is_ok() {
        return Ok(());
    }
    // Save As and cross-volume moves stage a complete sibling before publication.
    fs::create_dir_all(new.parent().unwrap_or(Path::new(".")))?;
    let tmp = tempfile::tempdir_in(new.parent().unwrap_or(Path::new(".")))?;
    for file in ["FORMAT", "versions.json"] {
        fs::copy(old.join(file), tmp.path().join(file))?;
    }
    for folder in ["objects", "audio"] {
        let src = old.join(folder);
        if !src.try_exists()? {
            continue;
        }
        for sub in fs::read_dir(src)? {
            let sub = sub?;
            if !sub.file_type()?.is_dir() {
                continue;
            }
            let dest = tmp.path().join(folder).join(sub.file_name());
            fs::create_dir_all(&dest)?;
            for entry in fs::read_dir(sub.path())? {
                let entry = entry?;
                if entry.file_type()?.is_file() {
                    fs::copy(entry.path(), dest.join(entry.file_name()))?;
                }
            }
        }
    }
    fs::rename(tmp.path(), new)?;
    if unsaved {
        fs::remove_dir_all(old)?
    }
    Ok(())
}
impl Timeline {
    fn run(&self, task: impl FnOnce(Store) -> Result<Event> + Send + 'static) {
        let Some(path) = self.writer.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        submit(move || {
            let _ = tx.send(task(Store(path)));
            if let Some(ctx) = ctx {
                ctx.request_repaint()
            }
        })
    }
    pub fn bind(&mut self, ctx: &Context, path: Option<&Path>) {
        self.ctx = Some(ctx.clone());
        if self.writer.is_none() {
            self.path = path.map(Path::to_owned);
            if let Some(p) = path {
                self.writer = Some(sidecar(p));
                self.load();
            }
        }
    }
    pub fn reopen(&mut self, uuid: String) {
        if uuid.len() == 32 && uuid.bytes().all(|c| c.is_ascii_hexdigit()) {
            self.uuid = uuid;
            self.start()
        }
    }
    fn load(&self) {
        self.run(|store| Ok(Event::Loaded(store.timeline()?)));
        self.run(|store| {
            if store.0.join("versions.json").try_exists()? {
                store.collect(COLLECTION_GRACE)?
            }
            Ok(Event::Done)
        })
    }
    fn start(&mut self) {
        if self.writer.is_some() {
            return;
        }
        let root = if cfg!(test) || std::env::var_os("VIBE_SCREENSHOT").is_some() {
            std::env::temp_dir().join("vibe-test-history")
        } else {
            std::env::home_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(".vibe/versions")
        };
        self.writer = Some(root.join(&self.uuid));
        self.load()
    }
    pub fn cloud_saved(&mut self, p: &Project) {
        self.flush();
        if self.path.is_some()
            && let Some(old) = self.writer.take()
        {
            self.path = None;
            self.start();
            self.run(move |s| {
                relocate(&old, &s.0, false)?;
                Ok(Event::Loaded(s.timeline()?))
            });
        }
        self.write(p.clone(), Author::Musician, "Saved to cloud".into())
    }
    pub fn saved(&mut self, path: &Path, p: &Project) {
        self.flush();
        let new = sidecar(path);
        if self.writer.as_ref() != Some(&new) {
            let old = self.writer.replace(new);
            let unsaved = self.path.is_none();
            self.path = Some(path.to_owned());
            self.run(move |store| {
                if let Some(old) = old {
                    relocate(&old, &store.0, unsaved)?
                }
                Ok(Event::Loaded(store.timeline()?))
            });
        }
        self.write(p.clone(), Author::Musician, "Saved project".into());
    }
    fn write(&mut self, p: Project, author: Author, summary: String) {
        self.start();
        self.run(move |s| Ok(Event::Added(s.record(&p, author, summary)?)))
    }
    pub fn flush(&mut self) {
        if let Some(b) = self.pending.take() {
            self.start();
            self.run(move |s| {
                Ok(Event::Added(s.record(
                    &b.after,
                    Author::Musician,
                    summary(&b.before, &b.after),
                )?))
            })
        }
    }
    pub fn edit(&mut self, before: &Project, after: &Project, destructive: Option<&str>) {
        self.revision += 1;
        let reason =
            destructive.or_else(|| (before.meter != after.meter).then_some("meter change"));
        if reason.is_some() || self.proposal.is_some() {
            self.flush()
        }
        if let Some(reason) = reason {
            self.write(before.clone(), Author::Musician, format!("Before {reason}"));
        } else if self.revision == 1 {
            self.start();
            let p = before.clone();
            self.run(move |s| {
                if s.0.join("versions.json").try_exists()? {
                    return Ok(Event::Done);
                }
                Ok(Event::Added(s.record(
                    &p,
                    Author::Musician,
                    "Starting point".into(),
                )?))
            });
        }
        if let Some((author, msg)) = self.proposal.take() {
            self.write(after.clone(), author, msg)
        } else if let Some(reason) = reason {
            self.write(after.clone(), Author::Musician, format!("After {reason}"))
        } else {
            let initial = self
                .pending
                .take()
                .map_or_else(|| before.clone(), |b| b.before);
            self.pending = Some(Burst {
                before: initial,
                after: after.clone(),
                at: Instant::now(),
            });
            if let Some(ctx) = &self.ctx {
                ctx.request_repaint_after(EDIT_IDLE)
            }
        }
    }
    pub fn restore(&mut self, h: String) {
        self.flush();
        let revision = self.revision;
        self.run(move |s| Ok(Event::Restored(Box::new(s.restore(&h)?), revision)))
    }
    pub fn turn(&self, id: u64) -> Option<String> {
        let key = format!("{id:016x}");
        self.rows
            .iter()
            .find(|(_, cp)| matches!(&cp.author,Author::Producer{turn,..} if *turn==key))
            .map(|(h, _)| h.clone())
    }
    pub fn poll(&mut self, ctx: &Context, can_restore: bool) -> Result<Option<Project>> {
        if let Some(b) = &self.pending {
            let remaining = EDIT_IDLE.saturating_sub(b.at.elapsed());
            if remaining.is_zero() && !ctx.input(|i| i.pointer.primary_down()) {
                self.flush()
            } else {
                ctx.request_repaint_after(remaining.max(Duration::from_millis(50)))
            }
        }
        while let Ok(event) = self.rx.try_recv() {
            match event? {
                Event::Done => {}
                Event::Loaded(rows) => self.rows = rows,
                Event::Added(row) => self.rows.insert(0, row),
                Event::Restored(p, revision) => {
                    ensure!(
                        can_restore && revision == self.revision,
                        "Song changed or is busy. Try restoring again."
                    );
                    return Ok(Some(*p));
                }
            }
        }
        Ok(None)
    }
}
fn summary(before: &Project, after: &Project) -> String {
    if before.bpm != after.bpm {
        return format!("Tempo · {} BPM", after.bpm);
    }
    if before.cues != after.cues {
        return format!("Edited cues · {} cues", after.cues.len());
    }
    for t in &after.tracks {
        let Some(old) = before.tracks.iter().find(|old| old.same_identity(t)) else {
            return format!("Added {}", t.name);
        };
        if t == old {
            continue;
        }
        for c in &t.clips {
            if !old.clips.iter().any(|o| o.id.0 == c.id.0 && o == c) {
                return format!("Edited {} · {}, {} notes", t.name, c.name, c.notes.len());
            }
        }
        return format!("Edited {}", t.name);
    }
    if before.tracks.len() > after.tracks.len() {
        return "Removed track".into();
    }
    format!("Edited {}", after.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files,
        model::{AutomationPoint, AutomationTarget, Clip, Sound, Track},
        plugins,
    };

    #[test]
    fn first_save_moves_unsaved_history_and_reopens_all_object_types() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Song.vibe");
        let mut t = Track::new("Keys", Sound::Keys);
        let mut clip = Clip::new("Chord", 0., 4.);
        clip.add(67, 1., 0.75, 0.82);
        clip.add(60, 0., 0.25, 0.9);
        t.clips.push(clip);
        t.automation
            .lane_mut(AutomationTarget::Pan)
            .points
            .push(AutomationPoint {
                beat: 1.,
                value: 0.12,
                ..Default::default()
            });
        let mut slot = plugins::Entry {
            path: PathBuf::new(),
            uid: "a".repeat(32),
            name: "Effect".into(),
            instrument: false,
            controls: vec![],
        }
        .slot();
        slot.set(5, 0.123456789012345);
        t.inserts.push(slot);
        let mut p = Project {
            tracks: vec![t],
            ..Default::default()
        };
        let audio = dir.path().join("audio.wav");
        let mut wav = hound::WavWriter::create(
            &audio,
            hound::WavSpec {
                channels: 1,
                sample_rate: 44100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for i in 0..4410 {
            wav.write_sample(i as i16)?
        }
        wav.finalize()?;
        files::add_audio(&mut p, &audio, 0.)?;
        files::add_audio(&mut p, &audio, 1.)?;
        let mut history = Timeline::default();
        let mut next = p.clone();
        next.bpm += 1.;
        history.edit(&p, &next, None);
        let old = history.writer.clone().unwrap();
        history.saved(&path, &next);
        drain();
        let ctx = Context::default();
        history.poll(&ctx, true)?;
        assert!(!old.exists());
        let mut reopened = Timeline::default();
        reopened.bind(&ctx, Some(&path));
        drain();
        reopened.poll(&ctx, true)?;
        assert_eq!(reopened.rows.len(), 3);
        reopened.restore(reopened.rows[2].0.clone());
        drain();
        let restored = reopened.poll(&ctx, true)?.unwrap();
        // Sample equality in the renderer uses allocation identity. A disk
        // round trip must preserve both the encoded bytes and decoded data.
        assert_eq!(files::cloud_file(&restored)?, files::cloud_file(&p)?);
        assert_eq!(restored.samples[0].frames, p.samples[0].frames);
        let ids = |p: &Project| {
            let t = &p.tracks[0];
            (
                t.inserts[0].id.0,
                t.automation.lane(AutomationTarget::Pan).unwrap().id.0,
            )
        };
        assert_eq!(ids(&restored), ids(&p));
        assert_eq!(restored.samples[0].source, p.samples[0].source);
        files::save(&p, &path)?;
        assert_eq!(ids(&files::load(&path)?.0), ids(&p));
        Ok(())
    }
}
