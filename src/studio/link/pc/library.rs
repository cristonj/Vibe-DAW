//! Every song on the hosting computer: its own projects, and the ones other
//! devices saved here. The wire accepts opaque IDs and revisions, never file
//! paths or native commands.
use super::*;
use crate::{files, studio::thread_store::Key};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, time::SystemTime};

/// More songs than this and the oldest stay off the list.
const LISTED: usize = 1000;
/// How long a decoded song waits in memory for the next request.
const KEEP: Duration = Duration::from_secs(300);
/// Songs with more decoded audio than this make room before they load again.
const HEAVY: usize = 512 << 20;
/// Where songs deleted from a phone go, beside the ones that stay.
const DELETED: &str = "Deleted songs";

#[derive(Clone)]
pub(super) struct Library {
    /// Songs that other devices saved here.
    dir: PathBuf,
    /// This computer's own projects are found from here.
    home: Option<PathBuf>,
    shared: Arc<Shared>,
}
#[derive(Default)]
struct Shared {
    own: Mutex<HashMap<String, PathBuf>>,
    heads: Mutex<Option<HashMap<PathBuf, (Stamp, Head)>>>,
    open: Mutex<Option<Open>>,
    summaries: Mutex<Vec<(PathBuf, Stamp, Vec<u8>)>>,
    snippets: Mutex<Previews>,
    undo: Mutex<steps::Undo>,
}
use crate::files::FileStamp as Stamp;
fn stamp(path: &Path) -> Result<Stamp> {
    let m = fs::symlink_metadata(path)?;
    ensure!(m.is_file(), "Expected a project");
    Ok(Stamp::from_metadata(&m)?)
}
/// What the list shows, without decoding any audio.
#[derive(Clone, Serialize, Deserialize)]
struct Head {
    revision: String,
    name: String,
    bpm: f32,
    /// Tells a copy of a song from another song with the same name.
    first: Value,
}
impl Head {
    fn new(bytes: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        struct File {
            project: Song,
        }
        #[derive(Deserialize)]
        struct Song {
            name: String,
            bpm: f32,
            #[serde(default)]
            tracks: Vec<Track>,
        }
        #[derive(Deserialize)]
        struct Track {
            #[serde(default)]
            id: Value,
        }
        let song = serde_json::from_slice::<File>(bytes)?.project;
        Ok(Self {
            revision: format!("{:x}", Sha256::digest(bytes)),
            name: song.name,
            bpm: song.bpm,
            first: song.tracks.into_iter().next().map_or(Value::Null, |t| t.id),
        })
    }
    fn wire(&self, id: &str, stamp: &Stamp) -> Value {
        let updated = stamp.modified.duration_since(SystemTime::UNIX_EPOCH);
        let updated = updated.unwrap_or_default().as_millis() as u64;
        json!({"id":id,"revision":self.revision,"name":self.name,"bpm":self.bpm,"legacy":false,"updatedAt":updated})
    }
}
pub(super) struct Prepared {
    pub(super) project: Project,
    image: Mutex<Option<tempfile::TempPath>>,
    path: PathBuf,
    before: Stamp,
    head: Head,
    change: Mutex<Option<steps::Change>>,
}
struct Open {
    path: PathBuf,
    stamp: Stamp,
    head: Head,
    project: Project,
    used: Instant,
}
pub(super) fn score_tracks(cmd: &mut Value) -> Result<Option<Vec<usize>>> {
    let mut tracks: Option<Vec<usize>> = serde_json::from_value(cmd["tracks"].take())?;
    if let Some(t) = &mut tracks {
        t.sort_unstable();
        t.dedup();
        ensure!(t.len() <= 256, "Too many tracks");
    }
    Ok(tracks)
}
impl Library {
    pub(super) fn new() -> Result<Self> {
        let home = std::env::home_dir().context("Home folder unavailable")?;
        let dir = home.join("Music/Vibe Connect");
        fs::create_dir_all(&dir)?;
        Ok(Self {
            home: Some(home),
            ..Self::at(dir)
        })
    }
    /// Only the songs in one folder.
    pub(super) fn at(dir: PathBuf) -> Self {
        Self {
            dir,
            home: None,
            shared: Default::default(),
        }
    }
    /// The projects saved on this computer: the automatic folder and any
    /// recent file outside it.
    fn find_own(&self) {
        let Some(home) = &self.home else { return };
        let mut paths = vec![];
        for entry in fs::read_dir(home.join("Music/Vibe Projects"))
            .into_iter()
            .flatten()
            .flatten()
        {
            paths.push(entry.path());
        }
        let recent = files::read_limited(&home.join(".vibe/recent.json"), 1 << 20);
        if let Ok(recent) = recent
            && let Ok(recent) = serde_json::from_slice::<Vec<PathBuf>>(&recent)
        {
            paths.extend(recent);
        }
        let own = paths
            .into_iter()
            .filter(|p| {
                p.is_absolute()
                    && !p.starts_with(&self.dir)
                    && !p.starts_with(home.join(".vibe"))
                    && p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("vibe"))
                    && stamp(p).is_ok()
            })
            .filter_map(|p| {
                let key = serde_json::to_vec(&Key::local(&p)).ok()?;
                Some((format!("{:x}", Sha256::digest(key))[..32].to_owned(), p))
            })
            .collect();
        *self.shared.own.lock().unwrap() = own;
    }
    /// The file behind an ID when it is one of this computer's own projects.
    pub(super) fn own(&self, id: &str) -> Option<PathBuf> {
        let find = || self.shared.own.lock().unwrap().get(id).cloned();
        find().or_else(|| {
            if self.dir.join(format!("{id}.vibe")).exists() {
                return None;
            }
            self.find_own();
            find()
        })
    }
    pub(super) fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            id.len() == 32 && id.bytes().all(|x| x.is_ascii_hexdigit()),
            "Invalid song identifier"
        );
        Ok(self
            .own(id)
            .unwrap_or_else(|| self.dir.join(format!("{id}.vibe"))))
    }
    /// A song and its revision from the actual bytes on disk.
    pub(super) fn read(&self, id: &str) -> Result<(Value, Vec<u8>)> {
        let path = self.path(id)?;
        let stamp = stamp(&path)?;
        let bytes = files::read_limited(&path, files::MAX_FILE)?;
        Ok((Head::new(&bytes)?.wire(id, &stamp), bytes))
    }
    fn remembered(&self) -> Option<PathBuf> {
        Some(self.home.as_ref()?.join(".vibe/connect-songs.json"))
    }
    /// Reads only songs that changed since they were last listed. Opening and
    /// writing a song verify it again.
    fn head(&self, path: &Path) -> Result<(Stamp, Head)> {
        let before = stamp(path)?;
        let mut heads = self.shared.heads.lock().unwrap();
        let heads = heads.get_or_insert_with(|| {
            self.remembered()
                .and_then(|p| files::read_limited(&p, 16 << 20).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        });
        if let Some((seen, head)) = heads.get(path)
            && *seen == before
        {
            return Ok((before, head.clone()));
        }
        let head = Head::new(&files::read_limited(path, files::MAX_FILE)?)?;
        if stamp(path)? == before {
            heads.insert(path.to_owned(), (before.clone(), head.clone()));
        }
        Ok((before, head))
    }
    /// Every song, newest first. A path is only for this computer.
    pub(super) fn list(&self) -> Result<Vec<(Value, Option<PathBuf>)>> {
        self.find_own();
        let mut songs = vec![];
        for entry in fs::read_dir(&self.dir)?.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "vibe")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                && self.path(id).is_ok_and(|p| p == path)
            {
                songs.push((id.to_owned(), path, false));
            }
        }
        let own = self.shared.own.lock().unwrap().clone();
        songs.extend(own.into_iter().map(|(id, path)| (id, path, true)));
        let age = |path: &Path| std::cmp::Reverse(stamp(path).ok().map(|s| s.modified));
        songs.sort_by_cached_key(|(_, path, _)| age(path));
        songs.truncate(LISTED);
        let known = |h: &Option<HashMap<_, _>>| h.as_ref().map_or(0, HashMap::len);
        let mut fresh = false;
        let mut found = vec![];
        for (id, path, own) in songs {
            let before = known(&self.shared.heads.lock().unwrap());
            if let Ok((stamp, head)) = self.head(&path) {
                fresh |= known(&self.shared.heads.lock().unwrap()) != before;
                found.push((id, path, own, stamp, head));
            }
        }
        if let Some(heads) = &mut *self.shared.heads.lock().unwrap() {
            let count = heads.len();
            heads.retain(|path, _| found.iter().any(|f| f.1 == *path));
            if (fresh || heads.len() != count)
                && let Some(file) = self.remembered()
            {
                let _ = files::atomic(&file, |f| Ok(serde_json::to_writer(f, heads)?));
            }
        }
        // Sharing a song used to leave its original behind. Show the newer one.
        let stale = |(_, _, own, at, head): &(String, PathBuf, bool, Stamp, Head)| {
            *own && head.first.as_u64().is_none_or(|id| id != 0)
                && !head.first.is_null()
                && found.iter().any(|(_, _, own, other, h)| {
                    !own && h.name == head.name
                        && h.first == head.first
                        && other.modified >= at.modified
                })
        };
        Ok(found
            .iter()
            .filter(|song| !stale(song))
            .map(|(id, path, own, stamp, head)| (head.wire(id, stamp), own.then(|| path.clone())))
            .collect())
    }

    pub(super) fn execute(&self, cmd: &mut Value) -> Result<Vec<u8>> {
        let id = cmd["id"].as_str().unwrap_or_default().to_owned();
        let revision = cmd["revision"].clone();
        match cmd["type"].as_str() {
            Some("song.new") => self.create(cmd),
            Some("song.copy") => self.copy(cmd),
            Some("list") => {
                let items: Vec<_> = self.list()?.into_iter().map(|(song, _)| song).collect();
                encode(
                    json!({"type":"result","items":items,"multiplex":true,"capabilities":tools::FEATURES}),
                )
            }
            Some("open") if cmd["local"] != true => {
                let (head, bytes) = self.read(&id)?;
                ensure!(
                    head["revision"] == revision,
                    "The song changed. Refresh the project list."
                );
                // The file is already the JSON the other side wants.
                Ok([br#"{"type":"result","file":"#, bytes.as_slice(), b"}"].concat())
            }
            Some("save") => {
                let new = cmd["id"].is_null();
                let id = if new {
                    format!("{:032x}", u128::from_le_bytes(random()?))
                } else {
                    id
                };
                let path = self.path(&id)?;
                let (project, legacy) = files::from_cloud(cmd["file"].take())?;
                ensure!(!legacy, "Only desktop songs can be shared");
                files::save_checked(&project, &path, || {
                    if new {
                        ensure!(!path.try_exists()?, "Project already exists");
                    } else {
                        ensure!(
                            self.read(&id)?.0["revision"] == revision,
                            "Another device changed this song. Save a copy or reopen the latest version."
                        );
                    }
                    Ok(())
                })?;
                encode(json!({"type":"result","item":self.read(&id)?.0}))
            }
            Some("score") => {
                let tracks = score_tracks(cmd)?;
                let (head, project) = self.load(&id)?;
                encode(score::ranged(&head["revision"], project, tracks, cmd)?)
            }
            _ => bail!("Unsupported Connect operation"),
        }
    }
}
use crate::{
    audio::{EXPORT_RATE, render_range},
    model::Project,
};

/// 15 minutes of 48 kHz stereo WAV is about 230 MB as base64.
const PREVIEW_SECONDS: f64 = 15. * 60.;
/// Oldest renders go first once the cache passes this size.
const PREVIEW_CACHE: usize = 384 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Previews(Vec<(String, Value, Vec<u8>)>);
impl Previews {
    fn get(&self, key: &str, revision: &Value) -> Option<Vec<u8>> {
        let found = self.0.iter().find(|(k, r, _)| k == key && r == revision);
        found.map(|(_, _, data)| data.clone())
    }
}
/// Finished audio in the best format the device says it can play.
fn sound(cmd: &Value, revision: &Value, frames: &[[f32; 2]]) -> Result<Vec<u8>> {
    let (format, bytes) = if flac(cmd) {
        ("flac", files::flac::encode(frames, EXPORT_RATE)?)
    } else {
        ("wav", wav(frames)?)
    };
    let audio = base64::engine::general_purpose::STANDARD.encode(bytes);
    encode(
        json!({"type":"result","revision":revision,"format":format,"rate":EXPORT_RATE,"channels":2,"audio":audio}),
    )
}
fn flac(cmd: &Value) -> bool {
    cmd["accept"]
        .as_array()
        .is_some_and(|formats| formats.iter().any(|f| f == "flac"))
}

impl Library {
    pub(super) fn check(&self, id: &str) -> Result<()> {
        stamp(&self.path(id)?).map(drop)
    }
    /// The decoded song. It stays ready for the requests that usually follow.
    pub(super) fn load(&self, id: &str) -> Result<(Value, Project)> {
        let path = self.path(id)?;
        let before = stamp(&path)?;
        let mut open = self.shared.open.lock().unwrap();
        if let Some(o) = open
            .as_mut()
            .filter(|o| o.path == path && o.stamp == before)
        {
            o.used = Instant::now();
            return Ok((o.head.wire(id, &before), o.project.clone()));
        }
        // Make room before decoding another song. The same song from before the
        // computer changed it is one step back for the phone.
        let old = open.take().filter(|o| {
            let audio = o.project.samples.iter().map(|s| s.pcm_bytes());
            o.path == path && audio.sum::<usize>() < HEAVY
        });
        let bytes = files::read_limited(&path, files::MAX_FILE)?;
        let (head, project) = thread::scope(|s| {
            let head = s.spawn(|| Head::new(&bytes));
            let project = files::from_bytes(&bytes);
            (head.join(), project)
        });
        let head = head.map_err(|_| anyhow::anyhow!("Could not read this song"))??;
        let mut project = project?.0;
        ensure!(
            stamp(&path)? == before,
            "The song changed. Refresh the project list."
        );
        if let Some(old) = old {
            steps::share(&mut project, &old.project);
            if old.project != project {
                self.shared.undo.lock().unwrap().replaced(
                    id,
                    json!(old.head.revision),
                    old.project,
                    &json!(head.revision),
                );
            }
        }
        let wire = head.wire(id, &before);
        *open = Some(Open {
            path,
            stamp: before,
            head,
            project: project.clone(),
            used: Instant::now(),
        });
        Ok((wire, project))
    }
    /// Serialize, hash and flush away from the interface and host lock.
    pub(super) fn prepare(&self, id: &str, p: Project, change: steps::Change) -> Result<Prepared> {
        let path = self.path(id)?;
        let (before, current) = self.head(&path)?;
        ensure!(
            current.revision == change.from,
            "The song changed. Reopen it before editing."
        );
        let file =
            tempfile::NamedTempFile::new_in(path.parent().context("Missing project folder")?)?
                .into_temp_path();
        let image = files::SaveCache::default().prepare(&p)?;
        let revision = thread::scope(|s| {
            let digest = s.spawn(|| image.digest());
            image.write(&file, || Ok(()))?;
            digest
                .join()
                .map_err(|_| anyhow::anyhow!("Could not check the saved song"))
        })?;
        let head = Head {
            revision,
            name: p.name.clone(),
            bpm: p.bpm,
            first: serde_json::to_value(p.tracks.first().map(|t| t.id))?,
        };
        Ok(Prepared {
            project: p,
            image: Mutex::new(Some(file)),
            path,
            before,
            head,
            change: Mutex::new(Some(change)),
        })
    }

    /// Studio has checked for unsaved changes and holds the pairing lock.
    pub(super) fn commit(
        &self,
        id: &str,
        edit: &Prepared,
        deadline: Instant,
    ) -> Result<(Value, Project)> {
        let path = &edit.path;
        ensure!(Instant::now() < deadline, "Request expired");
        ensure!(
            stamp(path)? == edit.before,
            "The song changed. Reopen it before editing."
        );
        let file = edit
            .image
            .lock()
            .unwrap()
            .take()
            .context("Edit already saved")?;
        file.persist(path)?;
        let stamp = stamp(path)?;
        let wire = edit.head.wire(id, &stamp);
        if let Some(change) = edit.change.lock().unwrap().take() {
            let mut undo = self.shared.undo.lock().unwrap();
            undo.committed(id, change, &wire["revision"]);
        }
        if let Ok(mut heads) = self.shared.heads.try_lock()
            && let Some(heads) = heads.as_mut()
        {
            heads.insert(path.clone(), (stamp.clone(), edit.head.clone()));
        }
        if let Ok(mut open) = self.shared.open.try_lock() {
            *open = Some(Open {
                path: path.clone(),
                stamp,
                head: edit.head.clone(),
                project: edit.project.clone(),
                used: Instant::now(),
            });
        }
        Ok((wire, edit.project.clone()))
    }
    /// Lets go of a song nobody asked about lately.
    pub(super) fn rest(&self) {
        let mut open = self.shared.open.lock().unwrap();
        if open.as_ref().is_some_and(|o| o.used.elapsed() >= KEEP) {
            *open = None;
        }
        self.shared.undo.lock().unwrap().rest();
    }
    /// The song one step before or after this revision.
    pub(super) fn step(&self, id: &str, revision: &Value, redo: bool) -> Result<Project> {
        self.shared.undo.lock().unwrap().step(id, revision, redo)
    }
    /// The phone's view of a song, with what Undo and Redo would do.
    pub(super) fn summarize(&self, id: &str, head: &Value, p: &Project) -> Value {
        let mut song = summary(head, p);
        self.shared.undo.lock().unwrap().describe(id, &mut song);
        json!({"type":"result","song":song})
    }
    /// Puts a song in the folder for deleted ones, where the computer can still
    /// find it. Studio has checked that the song is closed.
    pub(super) fn delete(&self, id: &str, revision: &Value, deadline: Instant) -> Result<Value> {
        ensure!(Instant::now() < deadline, "Request expired");
        let path = self.path(id)?;
        let (stamp, head) = self.head(&path)?;
        ensure!(
            head.revision == *revision,
            "The song changed. Refresh the list and look again before deleting it."
        );
        let folder = path
            .parent()
            .context("Missing project folder")?
            .join(DELETED);
        fs::create_dir_all(&folder)?;
        let safe: String = head
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " -_()'".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .take(80)
            .collect();
        let name = match safe.trim() {
            "" => "Untitled",
            name => name,
        };
        let to = (1..10_000)
            .map(|n| match n {
                1 => folder.join(format!("{name}.vibe")),
                n => folder.join(format!("{name} {n}.vibe")),
            })
            .find(|p| !p.exists())
            .context("Empty the Deleted songs folder on the computer first.")?;
        fs::rename(&path, to)?;
        self.shared.undo.lock().unwrap().forget(id);
        self.shared.own.lock().unwrap().remove(id);
        self.shared.open.lock().unwrap().take_if(|o| o.path == path);
        Ok(head.wire(id, &stamp))
    }
    /// A second song that starts out the same.
    fn copy(&self, cmd: &Value) -> Result<Vec<u8>> {
        let from = cmd["id"].as_str().context("Missing song")?;
        let name = cmd["name"].as_str().unwrap_or_default().trim();
        let (_, mut p) = self.load(from)?;
        ensure!(
            !name.is_empty() && name != p.name,
            "Give the copy its own name."
        );
        p.name = name.into();
        self.add(p)
    }
    /// Saves a new song in the shared folder.
    pub(super) fn add(&self, p: Project) -> Result<Vec<u8>> {
        p.validate()?;
        let id = format!("{:032x}", u128::from_le_bytes(random()?));
        let path = self.path(&id)?;
        files::save_checked(&p, &path, || {
            ensure!(!path.try_exists()?, "Project already exists");
            Ok(())
        })?;
        encode(self.summarize(&id, &self.read(&id)?.0, &p))
    }
    pub(super) fn song(&self, id: &str) -> Result<Vec<u8>> {
        let path = self.path(id)?;
        let now = stamp(&path)?;
        let ready = |all: &[(PathBuf, Stamp, Vec<u8>)]| {
            let found = all.iter().find(|(p, at, _)| *p == path && *at == now);
            found.map(|(_, _, bytes)| bytes.clone())
        };
        if let Some(bytes) = ready(&self.shared.summaries.lock().unwrap()) {
            return Ok(bytes);
        }
        let (head, p) = self.load(id)?;
        let bytes = encode(self.summarize(id, &head, &p))?;
        let mut all = self.shared.summaries.lock().unwrap();
        all.retain(|(p, _, _)| *p != path);
        if all.len() >= 24 {
            all.remove(0);
        }
        all.push((path, now, bytes.clone()));
        Ok(bytes)
    }
    pub(super) fn preview(
        &self,
        id: &str,
        cmd: &Value,
        cache: &Mutex<Previews>,
    ) -> Result<Vec<u8>> {
        // Serialize expensive renders separately from pairing and library writes.
        let mut cache = cache.lock().unwrap();
        let (_, head) = self.head(&self.path(id)?)?;
        let revision = json!(head.revision);
        ensure!(
            revision == cmd["revision"],
            "The song changed. Refresh the project list."
        );
        let key = format!("{id}/{}", flac(cmd));
        if let Some(data) = cache.get(&key, &revision) {
            return Ok(data);
        }
        let (head, p) = self.load(id)?;
        ensure!(
            head["revision"] == revision,
            "The song changed. Refresh the project list."
        );
        let end = end(&p);
        ensure!(
            p.clock().seconds(end.into()) <= PREVIEW_SECONDS,
            "Phone previews stop at 15 minutes. Export this song on the computer."
        );
        let frames = render_range(&p, 0., end, None, true, &|| false)?;
        let data = sound(cmd, &revision, &frames)?;
        cache.0.retain(|(k, _, _)| *k != key);
        while !cache.0.is_empty()
            && cache.0.iter().map(|e| e.2.len()).sum::<usize>() + data.len() > PREVIEW_CACHE
        {
            cache.0.remove(0);
        }
        if data.len() <= PREVIEW_CACHE {
            cache.0.push((key, revision, data.clone()));
        }
        Ok(data)
    }
}

fn end(p: &Project) -> f32 {
    p.tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.end()))
        .chain(p.cues.iter().map(|c| c.end().unwrap_or(c.start)))
        .fold(0., f32::max)
}
pub(super) fn summary(head: &Value, p: &Project) -> Value {
    let clock = p.clock();
    let sec = |b: f32| clock.seconds(b.into());
    let meter = p.meter.signature_at(0.);
    let mut sections = vec![];
    let mut lyrics = vec![];
    for c in &p.cues {
        let start = sec(c.start);
        if !c.lyric {
            sections.push(json!({"start":start,"text":c.text}));
            continue;
        }
        let words=c.words.iter().map(|w|{let b=c.start+w.start;
 json!({"text":w.text,"start":sec(b),"end":sec(b+w.duration),"say":w.say,"joined":w.joined,"stress":w.stress,"pitch":w.pitch})}).collect::<Vec<_>>();
        lyrics.push(json!({"cueId":format!("{:016x}",c.id.0),"start":start,"end":sec(c.end().unwrap_or(c.start)),"text":c.text,"singer":c.singer,"words":words}));
    }
    let mut remaining = 2000;
    let mut truncated = false;
    let mut tracks = Vec::with_capacity(p.tracks.len());
    for (index, t) in p.tracks.iter().enumerate() {
        let kind = if t.bus {
            "bus"
        } else if t.sound == crate::model::Sound::Audio
            || t.clips.iter().any(|c| c.sample.is_some())
        {
            "audio"
        } else {
            "midi"
        };
        let [r, g, b, _] = crate::skin::tint(t.tint, crate::skin::color(index)).to_array();
        let mut clips = Vec::with_capacity(t.clips.len());
        for c in &t.clips {
            let mut clip = json!({"name":c.name,"start":sec(c.start),"end":sec(c.end()),"startBeat":c.start,"beats":c.length});
            if let Some([r, g, b]) = c.tint {
                clip["color"] = json!(format!("#{r:02x}{g:02x}{b:02x}"));
            }
            if let Some(sample) = c.sample.and_then(|i| p.samples.get(i)) {
                let data = crate::dsp::stretch::ready(sample, c, &clock).unwrap_or_else(|| {
                    crate::dsp::stretch::Prepared {
                        sample: sample.clone(),
                        offset: c.offset.into(),
                        reversed: false,
                        looped: None,
                    }
                });
                let audio = crate::audio::Recording::prepared(data, c);
                let length = sec(c.end()) - sec(c.start);
                // Phones zoom in, so long clips get about twelve peaks a second.
                let count = (length * 12.).clamp(64., 600.) as u32;
                let step = length / f64::from(count);
                let peaks = (0..count)
                    .map(|i| {
                        let peak = audio
                            .peak(f64::from(i) * step, f64::from(i + 1) * step, length)
                            .min(1.);
                        (peak * 1000.).round() / 1000.
                    })
                    .collect::<Vec<_>>();
                clip["peaks"] = json!(peaks);
            } else {
                truncated |= c.notes.len() > remaining;
                clip["notes"] = Value::Array(
                    crate::panel::remote::notes(&clock, c)
                        .zip(c.notes.iter())
                        .take(remaining)
                        .enumerate()
                        .map(|(i, (mut v, n))| {
                            v["beat"] = json!(n.start);
                            v["duration"] = json!(n.duration);
                            v["index"] = json!(i);
                            v
                        })
                        .collect(),
                );
                remaining = remaining.saturating_sub(c.notes.len());
            }
            clips.push(clip);
        }
        let sound = if t.sound == crate::model::Sound::Pluck {
            json!("strings")
        } else {
            json!(t.sound)
        };
        tracks.push(json!({"name":t.name,"sound":sound,"kind":kind,"color":format!("#{r:02x}{g:02x}{b:02x}"),"volumeDb":t.volume_db,"solo":t.solo,"bus":t.bus,"pan":t.pan,"muted":t.mute,"clips":clips,"effects":tools::effects(t)}));
    }
    let tempo: Vec<_> = std::iter::once(json!({"beat":0,"second":0,"bpm":clock.bpm_at(0.)}))
        .chain(
            p.tempo
                .iter()
                .filter(|t| t.beat > 0.)
                .map(|t| json!({"beat":t.beat,"second":sec(t.beat),"bpm":t.bpm,"ramp":t.ramp})),
        )
        .collect();
    json!({"truncated":truncated,"id":head["id"],"revision":head["revision"],"name":p.name,"bpm":p.bpm,"key":p.key,"masterDb":p.master_db,"meter":[meter.numerator,meter.denominator],"tempo":tempo,"meters":p.meter.changes(),"duration":sec(end(p)),"sections":sections,"lyrics":lyrics,"tracks":tracks})
}
fn wav(frames: &[[f32; 2]]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut writer = hound::WavWriter::new(
        std::io::Cursor::new(&mut bytes),
        hound::WavSpec {
            channels: 2,
            sample_rate: EXPORT_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for sample in frames.iter().flatten() {
        writer.write_sample((sample.clamp(-1., 1.) * 32767.).round() as i16)?;
    }
    writer.finalize()?;
    Ok(bytes)
}
#[test]
fn timed_summary() {
    use crate::model::{Cue, Word};
    let mut p = Project {
        bpm: 120.,
        ..Default::default()
    };
    p.tracks.clear();
    p.cues.push(Cue::new(2., "Verse", false));
    let mut line = Cue::new(4., "Hold", true);
    line.words.push(Word {
        text: "Hold".into(),
        start: 1.,
        duration: 2.,
        ..Default::default()
    });
    p.cues.push(line);
    let s = summary(&json!({}), &p);
    assert_eq!(s["sections"][0]["start"], 1.);
    assert_eq!(s["lyrics"][0]["words"][0]["start"], 2.5);
    assert_eq!(s["duration"], 3.5);
}
#[test]
fn stereo_pcm() -> Result<()> {
    let bytes = wav(&[[1., -1.]])?;
    let mut reader = hound::WavReader::new(bytes.as_slice())?;
    assert_eq!(reader.spec().sample_rate, EXPORT_RATE);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(
        reader.samples::<i16>().collect::<hound::Result<Vec<_>>>()?,
        [32767, -32767]
    );
    Ok(())
}
#[test]
#[ignore = "performance test, run separately in release mode"]
fn listing_songs_with_recordings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let library = Library::at(tmp.path().into());
    let mut p = crate::model::Project::default();
    let frames = (0..48_000 * 60)
        .map(|i: i32| [(i % 977) as f32 / 977., (i % 613) as f32 / 613.])
        .collect();
    let audio = files::Sample::from_frames(frames, 48_000)?;
    files::add_sample(&mut p, "Vocal", audio, 0.)?;
    for i in 0..10 {
        files::save(&p, &library.path(&format!("{i:032x}"))?)?;
    }
    for pass in 0..3 {
        let now = std::time::Instant::now();
        library.execute(&mut json!({"type":"list"}))?;
        println!("List {pass} of 10 one-minute songs: {:.2?}", now.elapsed());
    }
    Ok(())
}
pub(super) fn beats(p: &Project, cmd: &Value, snippet: bool) -> Result<(f32, f32)> {
    let clock = p.clock();
    let end = clock.seconds(p.beats().into());
    let from = if !snippet && cmd["from"].is_null() {
        0.
    } else {
        cmd["from"].as_f64().context("Missing start time")?
    };
    let to = if !snippet && cmd["to"].is_null() {
        end
    } else {
        cmd["to"].as_f64().context("Missing end time")?
    };
    ensure!(
        from >= 0. && to > from && from < end && (!snippet || to - from <= 60.),
        "Invalid time range"
    );
    Ok((
        clock.beat(from) as f32,
        clock.beat(if snippet { to } else { to.min(end) }) as f32,
    ))
}

impl Library {
    pub(super) fn snippet(&self, id: &str, cmd: &Value) -> Result<Vec<u8>> {
        ensure!(cmd["version"] == "current", "Invalid snippet version");
        let track: Option<usize> = serde_json::from_value(cmd["track"].clone())?;
        // Apart from whole songs, so a short passage never waits for one.
        let mut cache = self.shared.snippets.lock().unwrap();
        let (head, p) = self.load(id)?;
        let revision = &head["revision"];
        ensure!(
            revision == &cmd["revision"],
            "The song changed. Refresh the project list."
        );
        let key = format!(
            "{id}/{}/{}/{}/{}",
            cmd["track"],
            cmd["from"],
            cmd["to"],
            flac(cmd)
        );
        if let Some(data) = cache.get(&key, revision) {
            return Ok(data);
        }
        let (a, b) = beats(&p, cmd, true)?;
        let frames = render_range(
            &p,
            a,
            b,
            track.as_ref().map(std::slice::from_ref),
            true,
            &|| false,
        )?;
        let data = sound(cmd, revision, &frames)?;
        cache.0 = vec![(key, revision.clone(), data.clone())];
        Ok(data)
    }
}

#[test]
fn phone_seconds_follow_tempo() {
    let mut p = Project::demo();
    p.bpm = 120.;
    p.tempo = vec![crate::model::TempoChange {
        beat: 2.,
        bpm: 60.,
        ramp: false,
    }]
    .into();
    assert_eq!(
        beats(&p, &json!({"from":0.5,"to":2.}), true).unwrap(),
        (1., 3.)
    );
    assert!(beats(&p, &json!({"from":0,"to":61}), true).is_err());
    let data = summary(&Value::Null, &p);
    assert_eq!(data["tempo"][1]["second"], 1.);
    assert_eq!(data["tempo"][1]["bpm"], 60.);
    assert_eq!(data["meters"][0]["bar"], 1);
    p.tracks[0].tint = None;
    p.tracks[0].clips[0].tint = Some([0x14, 0xdb, 0x4f]);
    let view = summary(&Value::Null, &p);
    assert_eq!(view["tracks"][0]["color"], "#a458ff");
    assert_eq!(view["tracks"][0]["clips"][0]["color"], "#14db4f");
}
#[test]
fn phone_note_budget() {
    let mut p = Project::demo();
    let c = &mut p.tracks[0].clips[0];
    c.notes = vec![c.notes[0]; 2001].into();
    let song = summary(&Value::Null, &p);
    assert_eq!(song["truncated"], true);
    assert_eq!(
        song["tracks"][0]["clips"][0]["notes"]
            .as_array()
            .unwrap()
            .len(),
        2000
    );
    assert_eq!(song["tracks"][1]["clips"][0]["notes"], json!([]));
}
#[test]
#[ignore = "performance test. Point VIBE_TEST_SONG at a large song, in release mode"]
fn a_large_song_reaches_the_phone_quickly() -> Result<()> {
    let song = std::env::var_os("VIBE_TEST_SONG").context("Set VIBE_TEST_SONG")?;
    let tmp = tempfile::tempdir()?;
    let library = Library::at(tmp.path().into());
    let id = format!("{:032x}", 7);
    fs::copy(song, library.path(&id)?)?;
    let previews = Mutex::new(Previews::default());
    let time = |what: &str, work: &dyn Fn() -> Result<Vec<u8>>| -> Result<Vec<u8>> {
        let now = std::time::Instant::now();
        let bytes = work()?;
        println!("{what}: {:.2?}, {} KB", now.elapsed(), bytes.len() / 1024);
        Ok(bytes)
    };
    let list = time("list", &|| library.execute(&mut json!({"type":"list"})))?;
    let revision = serde_json::from_slice::<Value>(&list)?["items"][0]["revision"].clone();
    for _ in 0..2 {
        time("song", &|| library.song(&id))?;
        time("score", &|| {
            library.execute(&mut json!({"type":"score","id":id,"from":0,"to":20}))
        })?;
        for accept in [json!(null), json!(["flac"])] {
            let cmd = json!({"revision":revision,"accept":accept});
            time("preview", &|| library.preview(&id, &cmd, &previews))?;
        }
    }
    Ok(())
}
#[test]
fn every_project_on_the_host_is_listed_once() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().to_owned();
    let dir = home.join("Music/Vibe Connect");
    let own = home.join("Music/Vibe Projects");
    for d in [&dir, &own, &home.join(".vibe"), &home.join("Elsewhere")] {
        fs::create_dir_all(d)?;
    }
    let song = |name: &str| {
        let mut p = Project::demo();
        p.name = name.into();
        p.tracks[0].id = crate::model::ObjectId(name.len() as u64);
        p
    };
    let library = Library {
        home: Some(home.clone()),
        ..Library::at(dir.clone())
    };
    let (mine, recent) = (own.join("Mine.vibe"), home.join("Elsewhere/Old.vibe"));
    files::save(&song("Mine"), &mine)?;
    files::save(&song("Recent one"), &recent)?;
    fs::write(own.join("Broken.vibe"), "{")?;
    fs::write(own.join("Notes.txt"), "private")?;
    let missing = home.join("Gone.vibe");
    fs::write(
        home.join(".vibe/recent.json"),
        serde_json::to_vec(&[&recent, &mine, &missing])?,
    )?;
    let names = |library: &Library| -> Result<Vec<String>> {
        let reply = library.execute(&mut json!({"type":"list"}))?;
        let text = String::from_utf8(reply)?;
        assert!(!text.contains("Elsewhere"), "A path left this computer");
        let reply: Value = serde_json::from_str(&text)?;
        let mut names: Vec<String> = (reply["items"].as_array().unwrap().iter())
            .map(|s| s["name"].as_str().unwrap().into())
            .collect();
        names.sort();
        Ok(names)
    };
    assert_eq!(names(&library)?, ["Mine", "Recent one"]);

    // Opening and changing one works on the project file itself.
    let id = library.list()?;
    let id = id.iter().find(|s| s.1.as_ref() == Some(&mine)).unwrap();
    let (id, revision) = (id.0["id"].as_str().unwrap(), &id.0["revision"]);
    assert_eq!(library.own(id), Some(mine.clone()));
    let mut next = song("Mine");
    next.bpm = 91.;
    library.execute(
        &mut json!({"type":"save","id":id,"revision":revision,"file":files::cloud_file(&next)?}),
    )?;
    assert_eq!(files::load(&mine)?.0.bpm, 91.);
    assert_eq!(library.load(id)?.1.bpm, 91.);

    // The copy an older Vibe shared replaces its original until that changes.
    files::save(&next, &dir.join(format!("{:032x}.vibe", 5)))?;
    assert_eq!(names(&library)?, ["Mine", "Recent one"]);
    // Another song may have the same name.
    let mut other = next.clone();
    other.tracks[0].id = crate::model::ObjectId(99);
    files::save(&other, &own.join("Other.vibe"))?;
    assert_eq!(names(&library)?, ["Mine", "Mine", "Recent one"]);
    fs::remove_file(&recent)?;
    // What was learned survives a restart.
    let library = Library {
        home: Some(home.clone()),
        ..Library::at(dir)
    };
    assert_eq!(names(&library)?, ["Mine", "Mine"]);
    Ok(())
}
