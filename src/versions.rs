//! See docs/versions.md, "Checkpoints" and "Interface". Each tab groups edits
//! into checkpoints. A single background queue serializes sidecar operations
//! across tabs, and drain waits for queued work at shutdown.
mod commands;
mod exchange;
mod git;
pub(crate) use git::github;
#[cfg(test)]
#[path = "versions/tests.rs"]
mod laws;
mod music;
mod repo;
mod store;
use crate::model::Project;
use anyhow::{Result, ensure};
use eframe::egui::Context;
pub use music::*;
#[allow(unused_imports)]
pub use repo::Repo;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
use store::Store;
pub use store::{Author, Checkpoint};
pub use store::{Entry, Status};

/// Summary of a turn's checkpoint while more of it may follow.
pub(crate) const LANDING: &str = "Edits in progress";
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
    GitSaved(String),
    Loaded(Vec<Row>, Status),
    Compare(Box<Project>, Diff),
    Parts(String, Diff),
    Reverted(Box<Project>, u64, String, String),
    Applied(Box<Project>, u64, String, String, String),
    Added(Row),
    Restored(Box<Project>, u64),
    /// A turn, whether to keep it, the revision it was checked at, and the song without it.
    Settled(u64, bool, u64, Result<Option<(Box<Project>, String)>>),
}
/// The answer to Keep or Discard for a Cue turn.
pub(crate) struct Settled {
    pub turn: u64,
    pub keep: bool,
    /// Why nothing was done.
    pub trouble: Option<String>,
}
struct Burst {
    before: Project,
    after: Project,
    at: Instant,
}
/// Per-tab checkpoint state, including pending edits and asynchronous results.
pub struct Timeline {
    location: std::sync::Arc<std::sync::Mutex<PathBuf>>,
    pub status: Status,
    pub compare: Option<(Box<Project>, Diff)>,
    pub listening: bool,
    pub parts: Option<(String, Diff)>,
    pub checked: std::collections::BTreeSet<String>,
    pub prompt: Option<(String, String, String)>,
    pub applied: Option<(String, String)>,
    /// The Cue turn that Keep or Discard is being checked for.
    pub settling: Option<u64>,
    pub(crate) settled: Vec<Settled>,
    /// The turn missing from the song that `poll` just returned.
    pub discarded: Option<u64>,
    pub uuid: String,
    pub rows: Vec<Row>,
    pub open: bool,
    pub selected: Option<String>,
    pub query: String,
    pub github_open: bool,
    pub github: github::Panel,
    pub git_notice: Option<String>,
    pub proposal: Option<(Author, String)>,
    /// A Producer turn that is still landing. Written once, when it ends or gives way.
    turn: Option<(Author, String, Project)>,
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
            location: Default::default(),
            status: Status {
                current: "Main".into(),
                ..Default::default()
            },
            compare: None,
            listening: false,
            parts: None,
            checked: Default::default(),
            prompt: None,
            applied: None,
            settling: None,
            settled: vec![],
            discarded: None,
            uuid: format!("{:032x}", u128::from_be_bytes(id)),
            rows: vec![],
            open: false,
            selected: None,
            query: String::new(),
            github_open: false,
            github: Default::default(),
            git_notice: None,
            proposal: None,
            turn: None,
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
        self.relocate_handle();
        self.run(|store| store.loaded());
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
                s.loaded()
            });
        }
        self.write(p.clone(), Author::Musician, "Saved to cloud".into())
    }
    /// A library placeholder becomes a named song. Queue its history copy
    /// after prior edits, then retire the placeholder only on success.
    pub fn promote(
        &mut self,
        old: &Path,
        path: &Path,
        p: &Project,
        retire: impl FnOnce() + Send + 'static,
    ) {
        if self.writer.is_none() {
            self.writer = Some(sidecar(old));
            self.path = Some(old.to_owned());
        }
        self.flush();
        let previous = self.writer.replace(sidecar(path)).unwrap();
        self.path = Some(path.to_owned());
        self.relocate_handle();
        let project = p.clone();
        self.run(move |store| {
            relocate(&previous, &store.0, false)?;
            let event = store.loaded()?;
            store.record(&project, Author::Musician, "Saved project".into())?;
            retire();
            Ok(event)
        });
        self.load();
    }
    pub fn saved(&mut self, path: &Path, p: &Project) {
        self.flush();
        let new = sidecar(path);
        if self.writer.as_ref() != Some(&new) {
            let old = self.writer.replace(new);
            let unsaved = self.path.is_none();
            self.path = Some(path.to_owned());
            self.relocate_handle();
            self.run(move |store| {
                if let Some(old) = old {
                    relocate(&old, &store.0, unsaved)?
                }
                store.loaded()
            });
        }
        self.write(p.clone(), Author::Musician, "Saved project".into());
    }
    fn write(&mut self, p: Project, author: Author, summary: String) {
        self.start();
        self.run(move |s| Ok(Event::Added(s.record(&p, author, summary)?)))
    }
    /// Saves the song as it is, so the Producer turn about to land can be taken back.
    pub fn begin_turn(&mut self, before: &Project) {
        self.flush();
        self.start_point(before);
    }
    /// The song after the newest edits of a running Producer turn.
    pub fn land(&mut self, author: Author, summary: String, after: &Project) {
        if self.pending.is_some() {
            self.flush()
        }
        self.revision += 1;
        self.turn = Some((author, summary, after.clone()));
    }
    /// The turn's own version is written next, so its edits so far need none.
    pub fn end_turn(&mut self) {
        self.turn = None;
    }
    fn start_point(&mut self, before: &Project) {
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
    pub fn flush(&mut self) {
        if let Some((author, summary, song)) = self.turn.take() {
            self.write(song, author, summary);
        }
        if let Some(b) = self.pending.take() {
            self.start();
            self.run(move |s| {
                Ok(Event::Added(s.record(
                    &b.after,
                    Author::Musician,
                    since(&b.before, &b.after),
                )?))
            })
        }
    }
    pub fn edit(&mut self, before: &Project, after: &Project, destructive: Option<&str>) {
        self.revision += 1;
        if self.turn.is_some() {
            self.flush()
        }
        let reason =
            destructive.or_else(|| (before.meter != after.meter).then_some("meter change"));
        if reason.is_some() || self.proposal.is_some() {
            self.flush()
        }
        // A Cue turn saved the song before its first edit. A second copy here would
        // make edits the musician made meanwhile look like part of the turn.
        if let Some(reason) = reason
            && self.proposal.is_none()
        {
            self.write(before.clone(), Author::Musician, format!("Before {reason}"));
        } else if self.revision == 1 {
            self.start_point(before);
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
    /// The checkpoint a name means now: a version, a tag, `HEAD`, a hash or its
    /// start, or a summary. `~1` after it is the one before.
    pub fn find(&self, reference: &str) -> Option<String> {
        let (name, back) = match reference.rsplit_once('~') {
            Some((name, n)) => (name, n.parse::<usize>().ok()?),
            None => (reference, 0),
        };
        let s = &self.status;
        let name = if name == "HEAD" {
            s.current.as_str()
        } else {
            name
        };
        let named = s.branches.get(name).or_else(|| s.tags.get(name));
        let part = name.len() >= 7 && name.bytes().all(|b| b.is_ascii_hexdigit());
        let mut hash = named.cloned().or_else(|| {
            let mut rows = self.rows.iter();
            let row = rows.find(|(h, cp)| (part && h.starts_with(name)) || cp.summary == name);
            row.map(|(h, _)| h.clone())
        })?;
        for _ in 0..back {
            let (_, cp) = self.rows.iter().find(|(h, _)| *h == hash)?;
            hash = cp.parents.first()?.clone();
        }
        Some(hash)
    }
    /// The song before and after a Producer turn, once it is recorded. Edits the
    /// musician made in between split a turn into several checkpoints.
    pub fn turn_pair(&self, id: u64) -> Option<(String, String)> {
        let key = format!("{id:016x}");
        let mut own = self
            .rows
            .iter()
            .filter(|(_, cp)| matches!(&cp.author, Author::Producer { turn, .. } if *turn == key));
        let newest = own.next()?;
        if newest.1.summary == LANDING {
            return None;
        }
        let (_, first) = own.next_back().unwrap_or(newest);
        Some((first.parents.first()?.clone(), newest.0.clone()))
    }
    /// The checkpoints a finished Cue turn wrote, newest first. Edits the musician
    /// made in between are not among them.
    pub fn turn_parts(&self, id: u64) -> Vec<&str> {
        let key = format!("{id:016x}");
        let own =
            |cp: &Checkpoint| matches!(&cp.author, Author::Producer { turn, .. } if *turn == key);
        let mut rows = self.rows.iter().filter(|(_, cp)| own(cp)).peekable();
        if rows.peek().is_some_and(|(_, cp)| cp.summary == LANDING) {
            return vec![];
        }
        rows.map(|(h, _)| h.as_str()).collect()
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
                Event::GitSaved(msg) => self.git_notice = Some(msg),
                Event::Loaded(rows, status) => {
                    self.rows = rows;
                    self.status = status;
                }
                Event::Compare(song, d) => self.compare = Some((song, d)),
                Event::Parts(h, d) => {
                    self.checked.clear();
                    self.parts = Some((h, d));
                }
                Event::Reverted(song, revision, branch, msg) => {
                    ensure!(
                        revision == self.revision && branch == self.status.current && can_restore,
                        "The song changed or is busy. Review the edits again."
                    );
                    self.revision += 1;
                    self.write((*song).clone(), Author::Musician, msg.clone());
                    self.applied = Some((branch, msg));
                    return Ok(Some(*song));
                }
                Event::Applied(song, revision, old, next, msg) => {
                    ensure!(
                        revision == self.revision && can_restore,
                        "Song changed or busy. Open History to review the saved version."
                    );
                    if old != next {
                        self.move_head(next);
                    }
                    self.revision += 1;
                    self.applied = Some((old, msg));
                    return Ok(Some(*song));
                }
                Event::Settled(turn, keep, revision, result) => {
                    self.settling = None;
                    ctx.request_repaint();
                    let fresh = revision == self.revision && (keep || can_restore);
                    let (song, trouble) = match result {
                        Err(e) => (None, Some(format!("{e:#}"))),
                        Ok(_) if !fresh => {
                            let why = "The song changed or was busy. Try again.";
                            (None, Some(why.into()))
                        }
                        Ok(song) => (song, None),
                    };
                    self.settled.push(Settled {
                        turn,
                        keep,
                        trouble,
                    });
                    if let Some((song, msg)) = song {
                        self.revision += 1;
                        self.write((*song).clone(), Author::Musician, msg.clone());
                        self.applied = Some((self.status.current.clone(), msg));
                        self.discarded = Some(turn);
                        return Ok(Some(*song));
                    }
                }
                Event::Added(row) => {
                    self.status
                        .branches
                        .insert(self.status.current.clone(), row.0.clone());
                    self.rows.insert(0, row)
                }
                Event::Restored(p, revision) => {
                    ensure!(
                        can_restore && revision == self.revision,
                        "Song changed or is busy. Try restoring again."
                    );
                    self.revision += 1;
                    return Ok(Some(*p));
                }
            }
        }
        Ok(None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files, plugins};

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
            programs: None,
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
        let audio2 = dir.path().join("audio2.wav");
        let mut wav2 = hound::WavWriter::create(
            &audio2,
            hound::WavSpec {
                channels: 1,
                sample_rate: 44100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for i in 0..4410 {
            wav2.write_sample((i * 2) as i16)?
        }
        wav2.finalize()?;
        files::add_audio(&mut p, &audio, 0.)?;
        files::add_audio(&mut p, &audio2, 1.)?;
        p.tracks[0].clips[0].notes[0].expression.pressure = 0.42;
        p.tracks[0].frozen = Some(crate::model::Frozen::single(1));
        p.tracks[0].sampler = Some(Box::new(serde_json::from_value(
            serde_json::json!({"zones":[{"sample":1,"root":60,"low":0,"high":127}]}),
        )?));
        p.tracks[1].clips[0].takes.push(crate::model::Take {
            name: "Second".into(),
            sample: 1,
            offset: 0.01,
            rating: 3,
        });
        p.tracks[1].clips[0].time.pitch = 1.;
        use crate::model::*;
        p.tempo.push(TempoChange {
            beat: 8.,
            bpm: 112.,
            ramp: true,
        });
        p.keys.push(KeyChange {
            beat: 8.,
            key: "G major".into(),
        });
        p.grooves.push(Groove {
            name: "Late".into(),
            grid: 0.5,
            steps: vec![(0.1, 0.7)],
        });
        let mut cue = Cue::new(0., "Hey", true);
        cue.singer = "Alto".into();
        cue.length = 2.;
        cue.words.push(Word {
            text: "Hey".into(),
            start: 0.,
            duration: 1.,
            say: "hay".into(),
            stress: true,
            pitch: Some(64),
            joined: false,
        });
        p.cues.push(cue);
        let keys = &mut p.tracks[0];
        keys.swing = Some(0.2);
        keys.disabled = true;
        keys.automation.lane_mut(AutomationTarget::Pan).points[0].curve = Curve::Hold;
        keys.clips[0].controls.push(ControlPoint {
            beat: 0.5,
            value: 0.7,
            control: Control::Modulation,
            glide: true,
        });
        keys.clips[0].group = Some(HexId::new());
        keys.clips[0].link = Some(HexId::new());
        let audio = &mut p.tracks[1].clips[0];
        audio.time.source_bpm = Some(90.);
        audio.time.stretch = 1.2;
        audio.time.formant = Some(1.);
        audio.time.markers = vec![
            WarpMarker {
                source: 0.,
                beat: 0.,
            },
            WarpMarker {
                source: 0.1,
                beat: 1.,
            },
        ]
        .into();
        audio.loop_region = Some(LoopRegion {
            start: 0.,
            end: 0.1,
            crossfade: 0.01,
        });
        p.master_fx.width = 0.8;
        p.tracks[0].fx.width = 0.9;
        p.tracks[0].folder = "Piano".into();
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
