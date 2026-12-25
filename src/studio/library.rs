//! Everything there is to put in a song, in one tree: its patterns, recordings,
//! files on this computer, projects, instruments, plug-in and effect presets. All disk and network
//! work is off the UI thread.
use super::*;
use crate::{
    dsp::analysis,
    edit::{self, Pattern, PatternKey, RackPattern},
    files::Sample,
    plugins,
    producer::{sample_catalog::RECORDINGS, sample_sources},
};
use anyhow::{Context as _, ensure};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, LazyLock},
    time::Instant,
};

mod keep;
mod presets;
use keep::Keep;

/// Files Vibe can place on a track.
pub(crate) const PLAYABLE: [&str; 12] = [
    "wav", "flac", "mp3", "ogg", "m4a", "mp4", "m4v", "mov", "aif", "aiff", "mid", "midi",
];
/// Everything playable except MIDI.
pub(crate) const AUDIO: &[&str] = PLAYABLE.split_at(10).0;
const MAX_FOLDERS: usize = 16;
const MAX_FILES: usize = 20_000;
/// The least room the arrangement keeps beside the docked browser.
const BESIDE: f32 = 660.;
const WIDTH: f32 = 296.;
/// How often an open browser looks for new files.
const LOOK: Duration = Duration::from_secs(4);
/// The levels a preview can play at, in decibels.
const LEVELS: std::ops::RangeInclusive<f32> = -40.0..=6.;

/// Something that can be heard, opened or put in the song.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Recording(usize),
    /// A recording this song already uses.
    Take(usize),
    File(PathBuf),
    Project(PathBuf),
    Preset(String, Box<ChannelFx>, Option<PathBuf>),
    Voice(Sound),
    Plugin(String),
    /// A sound for a plug-in, by the plug-in's class.
    Sound(String, String, plugins::Source),
    /// Asks a plug-in what sounds it comes with.
    AskSounds(String),
    /// Shows a plug-in's own window, adding the plug-in to the track if needed.
    Window(String),
    Pattern(PatternKey),
    /// A pattern for the whole rack.
    Rack(HexId),
    NewPattern,
    SavePreset,
    AddFolder,
}
impl Item {
    fn audible(&self) -> bool {
        match self {
            Self::Recording(_) | Self::Take(_) => true,
            Self::File(path) => !is_midi(path),
            _ => false,
        }
    }
    fn placeable(&self) -> bool {
        matches!(
            self,
            Self::Recording(_) | Self::Take(_) | Self::File(_) | Self::Pattern(_) | Self::Rack(_)
        )
    }
    /// Whether a track can take it when it is dropped there.
    pub(crate) fn suits(&self, t: &Track) -> bool {
        match self {
            Self::Pattern(_) | Self::Rack(_) => t.sound != Sound::Audio && !t.bus,
            _ => t.sound == Sound::Audio,
        }
    }
    fn command(&self) -> bool {
        matches!(
            self,
            Self::AddFolder
                | Self::SavePreset
                | Self::AskSounds(_)
                | Self::Window(_)
                | Self::NewPattern
        )
    }
}
/// Where a dropped sound goes. Without a track it gets its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub beat: f32,
    pub track: Option<usize>,
}

enum Kind {
    Head {
        key: String,
        open: bool,
        count: usize,
        root: Option<PathBuf>,
    },
    Leaf(Item),
    /// A favorite that is not here now, by its key.
    Away(String),
}
struct Row {
    depth: u8,
    name: String,
    /// Smaller, at the right.
    note: String,
    kind: Kind,
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
fn is_midi(path: &Path) -> bool {
    matches!(extension(path).as_str(), "mid" | "midi")
}

/// Every playable file under a folder, in reading order.
fn walk(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    let mut folders = vec![(root.to_owned(), 0)];
    while let Some((dir, depth)) = folders.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.is_dir() && depth < 12 {
                folders.push((path, depth + 1));
            } else if kind.is_file() && PLAYABLE.contains(&extension(&path).as_str()) {
                found.push(path);
                if found.len() >= MAX_FILES {
                    found.sort();
                    return found;
                }
            }
        }
    }
    found.sort();
    found
}

/// The tempo of a loop. None for a single hit or anything else whose length is
/// not a whole number of bars: guessing would play it at the wrong speed.
fn loop_tempo(name: &str, sample: &Sample) -> Option<f32> {
    let seconds = sample.seconds();
    let whole = |bpm: f32| {
        let beats = seconds * bpm / 60.;
        let near = (beats / 4.).round() * 4.;
        // A tail or trailing silence of a tenth of a beat is common.
        ((30.0..=300.).contains(&bpm) && near >= 4. && (beats - near).abs() < 0.12)
            .then(|| near * 60. / seconds)
    };
    let name = name.to_lowercase();
    if let Some(at) = name.find("bpm") {
        let digit = |c: &char| c.is_ascii_digit() || *c == '.';
        let gap = |c: char| matches!(c, ' ' | '_' | '-');
        let before: String = name[..at]
            .trim_end_matches(gap)
            .chars()
            .rev()
            .take_while(digit)
            .collect();
        let before: String = before.chars().rev().collect();
        let after: String = name[at + 3..]
            .trim_start_matches(gap)
            .chars()
            .take_while(digit)
            .collect();
        let said = before.parse().or_else(|_| after.parse()).ok();
        if let Some(bpm) = said.filter(|b| (30.0..=300.).contains(b)) {
            return whole(bpm).or(Some(bpm));
        }
    }
    if seconds < 1.5 {
        return None;
    }
    // A loop starts on a beat and lasts whole bars, so only a few tempos are possible.
    // Take the one whose beats, halves and quarters meet the hits.
    let hits = analysis::transients(&sample.frames, sample.rate, 0.85);
    let total: f32 = hits.iter().map(|h| h.strength).sum();
    if hits.len() < 4 || total <= 0. {
        return None;
    }
    let fits = |bars: &f32| {
        let bpm = bars * 240. / seconds;
        let met = |step: f32| {
            let close = |t: f32| {
                let off = (t / step - (t / step).round()) * step;
                (-(off / 0.018).powi(2)).exp()
            };
            hits.iter()
                .map(|h| h.strength * close(h.second))
                .sum::<f32>()
                / total
        };
        let beat = 60. / bpm;
        let fit = 0.5 * met(beat / 4.) + 0.3 * met(beat / 2.) + 0.2 * met(beat);
        (bpm, fit, fit * (1. - 0.1 * (bpm / 120.).log2().abs()))
    };
    [1., 2., 3., 4., 6., 8., 12., 16., 24., 32.]
        .iter()
        .map(fits)
        .filter(|(bpm, fit, _)| (60.0..=200.).contains(bpm) && *fit > 0.7)
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(bpm, ..)| bpm)
}

/// A clip that plays a recording from its start. A loop follows the song.
fn clip_of(p: &Project, name: &str, sample: &Sample, start: f32, bpm: Option<f32>) -> Clip {
    let length = match bpm {
        Some(bpm) => sample.seconds() * bpm / 60.,
        None => {
            let clock = p.clock();
            let end = clock.seconds(f64::from(start)) + f64::from(sample.seconds());
            clock.beat(end) as f32 - start
        }
    };
    let mut c = Clip::new(
        name,
        start,
        length.clamp(0.01, (MAX_BEATS - start).max(0.01)),
    );
    c.time.source_bpm = bpm;
    c
}

/// A sound playing along with the song without being part of it.
struct Guest {
    sample: Arc<Sample>,
    clip: Clip,
}

#[derive(Default, PartialEq)]
struct Found {
    folders: Vec<(PathBuf, Vec<PathBuf>)>,
    presets: Vec<(String, Box<ChannelFx>, PathBuf)>,
    cached: HashSet<String>,
    /// Preset files by the plug-in they are for.
    sounds: HashMap<String, Vec<PathBuf>>,
    /// Favorite files that are not there now.
    away: HashSet<PathBuf>,
}
fn scan(folders: Vec<PathBuf>, favorites: Vec<PathBuf>) -> Found {
    let home = std::env::home_dir().map(|h| h.join(".vibe"));
    let list = |dir: &str| {
        home.as_ref()
            .and_then(|h| std::fs::read_dir(h.join(dir)).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
    };
    let stem = |p: &Path| {
        p.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let mut presets: Vec<_> = list("presets")
        .filter(|p| extension(p) == "json")
        .filter_map(|p| {
            let fx = serde_json::from_slice(&files::read_limited(&p, 65536).ok()?).ok()?;
            Some((stem(&p), Box::new(fx), p))
        })
        .collect();
    presets.sort_by_key(|p| p.0.to_lowercase());
    Found {
        folders: folders
            .into_iter()
            .map(|f| {
                let files = walk(&f);
                (f, files)
            })
            .collect(),
        presets,
        sounds: plugins::preset_files(),
        cached: list("samples")
            .filter(|p| extension(p) == "audio")
            .map(|p| stem(&p))
            .collect(),
        away: favorites.into_iter().filter(|p| !p.exists()).collect(),
    }
}

/// Library recordings by instrument.
static SHELVES: LazyLock<BTreeMap<&'static str, Vec<usize>>> = LazyLock::new(|| {
    let mut shelves: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (i, r) in RECORDINGS.iter().enumerate() {
        let shelf = r.name.split_once(" · ").map_or(r.source, |(s, _)| s);
        shelves.entry(shelf).or_default().push(i);
    }
    shelves
});

/// The search, changes to the tree, recordings, recent projects, plug-ins with
/// how many sounds they have, and patterns.
type Built = (
    String,
    u64,
    Vec<String>,
    Vec<PathBuf>,
    Vec<(String, Option<usize>)>,
    Vec<Pattern>,
    // Patterns for the whole rack, with how many copies the song has.
    Vec<(RackPattern, usize)>,
);

/// The song's patterns, found again only when its clips change.
#[derive(Default)]
struct Phrases {
    clips: Vec<(String, SharedList<Clip>)>,
    kept: Vec<Clip>,
    all: Vec<Pattern>,
}
impl Phrases {
    /// The pattern a clip is a copy of.
    fn key(&self, c: &Clip) -> Option<PatternKey> {
        let key = c.link.map_or(PatternKey::Clip(c.id.0), PatternKey::Link);
        self.all.iter().any(|p| p.key == key).then_some(key)
    }
    fn read(&mut self, p: &Project) -> Vec<Pattern> {
        let known = self.kept == p.patterns
            && self.clips.len() == p.tracks.len()
            && self
                .clips
                .iter()
                .zip(&p.tracks)
                .all(|((name, clips), t)| *name == t.name && *clips == t.clips);
        if !known {
            let clips = p.tracks.iter().map(|t| (t.name.clone(), t.clips.clone()));
            self.clips = clips.collect();
            self.kept.clone_from(&p.patterns);
            self.all = edit::patterns(p);
        }
        self.all.clone()
    }
}

struct Asking {
    uid: String,
    project: u64,
    /// The channel that gets the sound.
    channel: Option<u64>,
    result: Receiver<Result<Option<plugins::Preset>>>,
}

pub(crate) struct Library {
    /// How it was last shown. Shortcuts are read before the panels are laid out.
    docked: Option<bool>,
    pub open: bool,
    query: String,
    /// Loops follow the tempo of the song.
    tempo: bool,
    unfolded: HashSet<String>,
    rows: Vec<Row>,
    /// What `rows` was built from.
    built: Option<Built>,
    phrases: Phrases,
    /// A row to scroll to, by its key.
    reveal: Option<String>,
    /// A plug-in at work in the background.
    asking: Option<Asking>,
    /// Counts changes to the tree.
    stamp: u64,
    found: Option<Found>,
    scanning: Option<(Instant, Receiver<Found>)>,
    /// When to look for new files again. None is now.
    due: Option<Instant>,
    /// Vibe was the front window at the last look.
    front: bool,
    keep: Keep,
    /// How loud previews are, in decibels.
    pub level: f32,
    naming: Option<presets::Naming>,
    pending: Option<Fetch>,
    preview: Option<Preview>,
    guest: Option<Guest>,
    dropped: Option<(Item, Place)>,
    error: String,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            docked: None,
            open: false,
            query: String::new(),
            tempo: true,
            unfolded: ["Favorites", "Recordings", "Files"]
                .map(str::to_owned)
                .into(),
            rows: vec![],
            built: None,
            phrases: Phrases::default(),
            reveal: None,
            asking: None,
            stamp: 0,
            found: None,
            scanning: None,
            due: None,
            front: true,
            keep: Keep::load(),
            level: 0.,
            naming: None,
            pending: None,
            preview: None,
            guest: None,
            dropped: None,
            error: String::new(),
        }
    }
}
struct Preview {
    item: Item,
    name: String,
    bpm: Option<f32>,
    song: Project,
    cursor: f32,
    playing: bool,
}
impl Preview {
    fn new(
        item: Item,
        name: &str,
        sample: Arc<Sample>,
        bpm: Option<f32>,
        song: f32,
    ) -> Result<Self> {
        // Without a tempo one beat is one second.
        let mut p = Project {
            bpm: if bpm.is_some() { song } else { 60. },
            repeat: false,
            ..Default::default()
        };
        files::add_sample(&mut p, "Preview", sample.clone(), 0.)?;
        p.tracks[0].clips[0] = Clip {
            sample: Some(0),
            ..clip_of(&p, "Preview", &sample, 0., bpm)
        };
        p.validate()?;
        Ok(Self {
            item,
            name: name.to_owned(),
            bpm,
            song: p,
            cursor: 0.,
            playing: false,
        })
    }
    /// Length in beats of the preview.
    fn duration(&self) -> f32 {
        self.song.tracks[0].clips[0].length
    }
    fn transport(&mut self, player: &audio::Player, play: bool) {
        // The song's metronome has no part in a sound on its own.
        player.click(0., 0.);
        let end = self.duration();
        if play && self.cursor >= end {
            self.cursor = 0.;
        }
        if play {
            player.start_song(self.song.clone(), self.cursor, true, Some(end));
        } else if self.playing {
            player.update(&self.song, self.cursor, false);
        }
        self.playing = play;
    }
    fn tick(&mut self, player: &audio::Player, ctx: &Context) {
        if !self.playing {
            return;
        }
        let (beat, ended, failed) = player.status();
        let end = self.duration();
        self.cursor = player
            .audible_position()
            .map_or(beat, |(b, t)| b + t as f32)
            .min(end);
        if ended || failed {
            self.playing = false;
            self.cursor = if failed { 0. } else { end };
        } else {
            ctx.request_repaint();
        }
    }
}

/// Builds the rows that are open, or every match while searching.
struct Tree<'a> {
    words: Vec<&'a str>,
    keep: &'a Keep,
    unfolded: &'a HashSet<String>,
    rows: Vec<Row>,
}
impl Tree<'_> {
    fn head(
        &mut self,
        depth: u8,
        key: String,
        name: &str,
        count: usize,
        root: Option<PathBuf>,
        inside: impl FnOnce(&mut Self),
    ) {
        let search = !self.words.is_empty();
        let open = search || self.unfolded.contains(&key);
        let at = self.rows.len();
        self.rows.push(Row {
            depth,
            name: name.to_owned(),
            note: String::new(),
            kind: Kind::Head {
                key,
                open,
                count,
                root,
            },
        });
        if open {
            inside(self);
        }
        if search {
            let leaves = |r: &&Row| matches!(r.kind, Kind::Leaf(_));
            let hits = self.rows[at + 1..].iter().filter(leaves).count();
            if hits == 0 {
                self.rows.truncate(at);
            } else if let Kind::Head { count, .. } = &mut self.rows[at].kind {
                *count = hits;
            }
        }
    }
    fn leaf(&mut self, depth: u8, name: &str, more: &str, item: Item) {
        let kept = self.keep.get(&item);
        let tags = kept.map(|k| k.tags.join(", ")).unwrap_or_default();
        let matches = self.words.is_empty() || {
            let star = if kept.is_some_and(|k| k.favorite) {
                "favorite"
            } else {
                ""
            };
            let text = format!("{name} {more} {tags} {star}").to_lowercase();
            self.words.iter().all(|w| text.contains(w))
        };
        if matches {
            self.rows.push(Row {
                depth,
                name: name.to_owned(),
                note: tags,
                kind: Kind::Leaf(item),
            });
        }
    }
    /// A command. It is not something to search for.
    fn command(&mut self, depth: u8, name: &str, item: Item) {
        if self.words.is_empty() {
            self.leaf(depth, name, "", item);
        }
    }
    /// Files share a sorted list, so each folder is a run of it.
    fn files(&mut self, depth: u8, base: &Path, files: &[PathBuf]) {
        let mut plain = vec![];
        let mut i = 0;
        while i < files.len() {
            let rest = files[i].strip_prefix(base).unwrap_or(&files[i]);
            let mut parts = rest.components();
            let (Some(first), Some(_)) = (parts.next(), parts.next()) else {
                plain.push(&files[i]);
                i += 1;
                continue;
            };
            let folder = base.join(first);
            let n = files[i..].partition_point(|f| f.starts_with(&folder));
            let inside = &files[i..i + n.max(1)];
            self.head(
                depth,
                format!("file:{}", folder.display()),
                &first.as_os_str().to_string_lossy(),
                inside.len(),
                None,
                |t| t.files(depth + 1, &folder, inside),
            );
            i += n.max(1);
        }
        for path in plain {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let folder = path.parent().unwrap_or(base).to_string_lossy();
            self.leaf(depth, &name, &folder, Item::File(path.clone()));
        }
    }
}

type Loaded = (Arc<Sample>, Option<f32>);
struct Fetch {
    _token: Arc<()>,
    item: Item,
    name: String,
    add: Option<Place>,
    project: u64,
    result: Receiver<Result<Loaded>>,
}

impl Library {
    pub(super) fn previewing(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| p.playing)
    }
    pub(super) fn example(&mut self) {
        self.open = true;
        let index = RECORDINGS.iter().position(|r| r.id == "guitar-e3").unwrap();
        self.unfolded
            .insert(format!("shelf:{}", RECORDINGS[index].source));
        if let Ok(sample) = sample_sources::load(&RECORDINGS[index], &|| false)
            && let Ok(mut preview) = Preview::new(
                Item::Recording(index),
                RECORDINGS[index].name,
                sample,
                None,
                120.,
            )
        {
            preview.cursor = preview.duration() * 0.31;
            self.preview = Some(preview);
        }
    }
    pub(super) fn example_favorites(&mut self) {
        self.unfolded.remove("Recordings");
        self.unfolded.insert("Instruments".into());
        self.level = -8.;
        let guitar = RECORDINGS.iter().position(|r| r.id == "guitar-e3").unwrap();
        let away = Item::Plugin("a".repeat(32));
        for (item, name, tags) in [
            (Item::Recording(guitar), "Electric guitar E3", "warm, dry"),
            (Item::Voice(Sound::Pad), "Silk pad", ""),
            (away, "Room", ""),
        ] {
            let _ = self.keep.change(&item, name, |k| {
                k.favorite = true;
                k.tags = keep::tags(tags);
            });
        }
    }
    /// The song with the previewed sound in it, when one plays along.
    pub(super) fn with_guest(&self, song: &Project) -> Option<Project> {
        let guest = self.guest.as_ref()?;
        let mut song = song.clone();
        let mut t = Track::new("Preview", Sound::Audio);
        t.volume_db = self.level;
        // It must be heard next to soloed tracks too.
        t.solo = song.tracks.iter().any(|t| t.solo);
        let mut c = guest.clip.clone();
        c.sample = Some(song.samples.len());
        song.samples.push(guest.sample.clone());
        t.clips.push(c);
        song.tracks.push(t);
        Some(song)
    }
    pub(super) fn dismiss_guest(&mut self) -> bool {
        self.guest.take().is_some()
    }
    /// Dropped on the arrangement.
    pub(crate) fn drop_on(&mut self, item: Item, place: Place) {
        self.dropped = Some((item, place));
    }
    pub(super) fn show_patterns(&mut self) {
        self.open = true;
        self.unfolded.insert("Patterns".into());
    }
    /// Opens a plug-in's presets.
    pub(super) fn show_presets(&mut self, uid: &str) {
        let key = format!("sounds:{uid}");
        self.open = true;
        self.query.clear();
        self.error.clear();
        self.unfolded.extend(["Sounds".to_owned(), key.clone()]);
        self.reveal = Some(key);
        self.stamp += 1;
    }
    fn rescan(&mut self, folders: Vec<PathBuf>, ctx: &Context) {
        if cfg!(test) {
            self.found = Some(Found {
                folders: folders.into_iter().map(|f| (f.clone(), walk(&f))).collect(),
                ..Default::default()
            });
            self.stamp += 1;
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scanning = Some((Instant::now(), rx));
        let wake = ctx.clone();
        let favorites = self.keep.files();
        std::thread::spawn(move || {
            let _ = tx.send(scan(folders, favorites));
            wake.request_repaint();
        });
    }
    fn build(&mut self, p: &Project, recent: &[PathBuf], titles: impl Fn(&Path) -> String) {
        let mut takes = vec![String::new(); p.samples.len()];
        for c in p.tracks.iter().flat_map(|t| &t.clips) {
            if let Some(name) = c.sample.and_then(|i| takes.get_mut(i))
                && name.is_empty()
            {
                name.clone_from(&c.name);
            }
        }
        let plugs = plugins::approved();
        let known = |e: &Arc<plugins::Entry>| (e.uid.clone(), e.programs.as_ref().map(Vec::len));
        let key = (
            self.query.trim().to_lowercase(),
            self.stamp,
            takes,
            recent.to_vec(),
            plugs.iter().map(known).collect::<Vec<_>>(),
            self.phrases.read(p),
            edit::rack_patterns(p)
                .into_iter()
                .map(|r| (r.places(p).len(), r))
                .map(|(uses, r)| (r, uses))
                .collect::<Vec<_>>(),
        );
        if self.built.as_ref() == Some(&key) {
            return;
        }
        let mut tree = Tree {
            words: key.0.split_whitespace().collect(),
            keep: &self.keep,
            unfolded: &self.unfolded,
            rows: vec![],
        };
        // A search finds favorites where they are.
        if tree.words.is_empty() && self.keep.favorites() > 0 {
            let list = self.keep.list(self.found.as_ref());
            let count = list.len();
            tree.head(0, "Favorites".into(), "Favorites", count, None, |t| {
                for (key, kept, item) in list {
                    match item {
                        Some(item) => t.leaf(1, &kept.name, "", item),
                        None => t.rows.push(Row {
                            depth: 1,
                            name: kept.name.clone(),
                            note: "Not found".into(),
                            kind: Kind::Away(key.to_owned()),
                        }),
                    }
                }
            });
        }
        let takes = &key.2;
        tree.head(0, "Song".into(), "This song", takes.len(), None, |t| {
            for (i, name) in takes.iter().enumerate() {
                let name = if name.is_empty() { "Recording" } else { name };
                t.leaf(1, name, "", Item::Take(i));
            }
        });
        // The parts of a rack pattern are listed as the one they make up.
        let part = |one: &Pattern| match one.key {
            PatternKey::Link(link) => key.6.iter().any(|(r, _)| r.has(link)),
            PatternKey::Clip(_) => false,
        };
        let phrases: Vec<_> = key.5.iter().filter(|one| !part(one)).collect();
        let count = phrases.len() + key.6.len();
        tree.head(0, "Patterns".into(), "Patterns", count, None, |t| {
            for (r, uses) in &key.6 {
                let rows = t.rows.len();
                t.leaf(1, &r.name, "pattern rack", Item::Rack(r.id));
                if let Some(row) = t.rows.get_mut(rows) {
                    row.note = match uses {
                        0 => "Not in song".into(),
                        1 => "Whole rack".into(),
                        n => format!("Whole rack ×{n}"),
                    };
                }
            }
            for one in phrases {
                let rows = t.rows.len();
                let more = format!("pattern {}", one.track);
                t.leaf(1, &one.name, &more, Item::Pattern(one.key));
                if let Some(row) = t.rows.get_mut(rows) {
                    row.note = match one.uses {
                        0 => "Not in song".into(),
                        1 => one.track.clone(),
                        n => format!("{} ×{n}", one.track),
                    };
                }
            }
            t.command(1, "New pattern", Item::NewPattern);
        });
        let folders = self.found.as_ref().map_or(&[][..], |f| &f.folders);
        let count = folders.iter().map(|f| f.1.len()).sum();
        tree.head(0, "Files".into(), "Files", count, None, |t| {
            for (root, files) in folders {
                let name = root.file_name().unwrap_or(root.as_os_str());
                let key = format!("file:{}", root.display());
                let name = name.to_string_lossy();
                t.head(1, key, &name, files.len(), Some(root.clone()), |t| {
                    t.files(2, root, files)
                });
            }
            t.command(1, "Add a folder…", Item::AddFolder);
        });
        let count = RECORDINGS.len();
        tree.head(0, "Recordings".into(), "Recordings", count, None, |t| {
            for (shelf, inside) in SHELVES.iter() {
                let key = format!("shelf:{shelf}");
                t.head(1, key, shelf, inside.len(), None, |t| {
                    for &i in inside {
                        let r = &RECORDINGS[i];
                        let name = r.name.split_once(" · ").map_or(r.name, |(_, n)| n);
                        let more = format!("{} {} {} {}", r.name, r.tags, r.id, r.source);
                        t.leaf(2, name, &more, Item::Recording(i));
                    }
                });
            }
        });
        let count = Sound::SYNTHS.len() + plugs.iter().filter(|e| e.instrument).count();
        let entry = |e: &Arc<plugins::Entry>| Item::Plugin(e.uid.clone());
        tree.head(0, "Instruments".into(), "Instruments", count, None, |t| {
            for sound in Sound::SYNTHS {
                t.leaf(1, sound.name(), "instrument synth", Item::Voice(sound));
            }
            for e in plugs.iter().filter(|e| e.instrument) {
                t.leaf(1, &e.name, "vst instrument", entry(e));
            }
        });
        let files = |uid: &str| {
            let found = self.found.as_ref().and_then(|f| f.sounds.get(uid));
            found.map_or(&[][..], Vec::as_slice)
        };
        let sounds =
            |e: &plugins::Entry| e.programs.as_ref().map_or(0, Vec::len) + files(&e.uid).len();
        if !plugs.is_empty() {
            let count = plugs.iter().map(|e| sounds(e)).sum();
            tree.head(0, "Sounds".into(), "Plug-in presets", count, None, |t| {
                for e in &plugs {
                    let key = format!("sounds:{}", e.uid);
                    let item =
                        |name: &str, source| Item::Sound(e.uid.clone(), name.to_owned(), source);
                    t.head(1, key, &e.name, sounds(e), None, |t| {
                        let more = format!("{} preset", e.name);
                        for one in e.programs.iter().flatten() {
                            let source = plugins::Source::Program(one.unit, one.index);
                            t.leaf(2, &one.name, &more, item(&one.name, source));
                        }
                        for path in files(&e.uid) {
                            let name = path.file_stem().unwrap_or_default().to_string_lossy();
                            let source = plugins::Source::File(path.clone());
                            t.leaf(2, &name, &more, item(&name, source));
                        }
                        if e.programs.is_none() {
                            t.command(
                                2,
                                "Look for built-in presets",
                                Item::AskSounds(e.uid.clone()),
                            );
                        }
                        t.command(2, "Choose in its own window", Item::Window(e.uid.clone()));
                    });
                }
            });
        }
        let saved = self.found.as_ref().map_or(&[][..], |f| &f.presets);
        let count = saved.len()
            + crate::mixer::PRESETS.len()
            + plugs.iter().filter(|e| !e.instrument).count();
        tree.head(0, "Effects".into(), "Effects", count, None, |t| {
            for (name, fx, path) in saved {
                let item = Item::Preset(name.clone(), fx.clone(), Some(path.clone()));
                t.leaf(1, name, "effect preset saved", item);
            }
            for name in crate::mixer::PRESETS {
                let fx = Box::new(crate::mixer::preset(name));
                t.leaf(
                    1,
                    name,
                    "effect preset",
                    Item::Preset(name.into(), fx, None),
                );
            }
            for e in plugs.iter().filter(|e| !e.instrument) {
                t.leaf(1, &e.name, "vst effect", entry(e));
            }
            t.command(1, "Save this track’s effects", Item::SavePreset);
        });
        tree.head(0, "Projects".into(), "Projects", recent.len(), None, |t| {
            for path in recent {
                t.leaf(1, &titles(path), "project", Item::Project(path.clone()));
            }
        });
        self.rows = tree.rows;
        self.built = Some(key);
    }
    fn deck(
        &mut self,
        ui: &mut Ui,
        player: Option<&audio::Player>,
        blocked: bool,
        along: Option<f32>,
    ) -> bool {
        let mut again = false;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 8., BASE);
        let Some(preview) = &mut self.preview else {
            centered_text(
                p,
                r.center(),
                "Choose a sound to preview its waveform",
                bold(13.),
                DIM,
            );
            return false;
        };
        let button = Rect::from_center_size(r.left_center() + vec2(30., 0.), Vec2::splat(36.));
        let hit = ui.interact(button, ui.id().with("preview transport"), Sense::click());
        // While the song plays, its transport carries the sound.
        let playing = preview.playing || along.is_some();
        if let Some(at) = along {
            preview.cursor = at.clamp(0., 1.) * preview.duration();
        }
        let label = if playing {
            "Pause sample"
        } else {
            "Play sample"
        };
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !blocked, label));
        let face = key_face(
            p,
            button,
            &hit,
            if blocked { BORDER } else { ACCENT },
            false,
        );
        icon(
            p,
            face.center(),
            if playing { Icon::Pause } else { Icon::Play },
            BASE,
        );
        let wave = Rect::from_min_max(r.min + vec2(62., 31.), r.max - vec2(14., 8.));
        let sample = &preview.song.samples[0];
        let duration = preview.duration();
        let x = wave.left() + wave.width() * preview.cursor / duration;
        super::thread_browser::clipped(
            p,
            pos2(wave.left(), r.top() + 17.),
            wave.width() - 112.,
            &preview.name,
            bold(13.),
            FG,
        );
        text(
            p,
            pos2(wave.right(), r.top() + 17.),
            Align2::RIGHT_CENTER,
            match preview.bpm {
                Some(bpm) => format!("{bpm:.0} BPM · {:.0} beats", duration),
                None => format!("{:.2} / {:.2} s", preview.cursor, duration),
            },
            12.,
            DIM,
        );
        let bars = (wave.width() / 3.) as usize;
        let frames = sample.frames.len();
        let drift = brand_phase(ui.ctx(), Id::new("preview waveform"));
        for j in 0..bars {
            let peak = sample.peak(j * frames / bars, (j + 1) * frames / bars);
            let t = (j as f32 + 0.5) / bars as f32;
            let mid = pos2(wave.left() + wave.width() * t, wave.center().y);
            let color = brand((t - drift).abs());
            p.rect_filled(
                Rect::from_center_size(
                    mid,
                    vec2(2., (peak.sqrt().min(1.) * wave.height()).max(2.)),
                ),
                1.,
                if mid.x <= x {
                    color
                } else {
                    color.lerp_to_gamma(BORDER, 0.58)
                },
            );
        }
        p.vline(x, wave.y_range(), Stroke::new(1.3_f32, FG));
        let seek = ui
            .interact(
                wave,
                ui.id().with("sample position"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let toggle = hit.on_hover_text(label).clicked();
        if toggle && !blocked && (player.is_none() || along.is_some()) {
            again = true;
        } else if !blocked && let Some(player) = player {
            if toggle {
                preview.transport(player, !preview.playing);
            }
            if (seek.clicked() || seek.dragged())
                && let Some(pos) = seek.interact_pointer_pos()
            {
                preview.cursor = ((pos.x - wave.left()) / wave.width()).clamp(0., 1.) * duration;
                if preview.playing {
                    preview.transport(player, preview.cursor < duration);
                }
            }
        }
        again
    }
}

impl Studio {
    fn browser_docks(&self, ctx: &Context) -> bool {
        ctx.available_rect().width() >= WIDTH + BESIDE
    }
    /// The browser is a window over the studio, not a panel in it.
    pub(super) fn browser_covers(&self, ctx: &Context) -> bool {
        self.library.open
            && !self
                .library
                .docked
                .unwrap_or_else(|| self.browser_docks(ctx))
    }
    /// The browser beside the arrangement, or over it in a small window.
    pub(super) fn browser(&mut self, ctx: &Context) {
        self.browser_work(ctx);
        if !self.library.open {
            return;
        }
        let mut open = true;
        let docked = self.browser_docks(ctx);
        self.library.docked = Some(docked);
        if docked {
            SidePanel::left("browser")
                .default_width(WIDTH)
                .width_range(250.0..=(ctx.available_rect().width() - BESIDE).clamp(250., 460.))
                .resizable(true)
                .frame(frame(PANEL, 12, 10))
                .show(ctx, |ui| {
                    console_panel(ui, vec2(12., 10.), PANEL);
                    self.guide.area(
                        crate::producer::places::Place::Browser,
                        ui.max_rect().expand2(vec2(12., 10.)),
                    );
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(title("Browser", 16.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if tool(ui, Icon::Close, "Close browser").clicked() {
                                open = false;
                            }
                        });
                    });
                    self.browser_body(ui);
                });
        } else {
            studio_window(ctx, "Browser", &mut open, 420., |ui| {
                let height = (ctx.screen_rect().height() - 150.).clamp(240., 520.);
                ui.allocate_ui(vec2(420., height), |ui| {
                    ui.set_height(height);
                    self.guide
                        .area(crate::producer::places::Place::Browser, ui.max_rect());
                    self.browser_body(ui);
                });
            });
        }
        if !open {
            self.library.open = false;
            self.stop_browser();
        }
    }
    fn stop_browser(&mut self) {
        let lib = &mut self.library;
        lib.pending = None;
        lib.found = None;
        lib.scanning = None;
        lib.due = None;
        lib.naming = None;
        if let (Some(preview), Some(player)) = (&mut lib.preview, &self.player) {
            preview.transport(player, false);
        }
        lib.preview = None;
        if lib.dismiss_guest() {
            self.refresh_playback();
        }
    }
    /// Looks for new files now and then, and when Vibe comes to the front.
    fn look_again(&mut self, ctx: &Context) {
        let lib = &mut self.library;
        let front = ctx.input(|i| i.focused);
        if front && !lib.front {
            lib.due = None;
        }
        lib.front = front;
        if lib.scanning.is_some() || !front && lib.found.is_some() {
            return;
        }
        let now = Instant::now();
        match lib.due {
            Some(due) if due > now => ctx.request_repaint_after(due - now),
            _ => {
                let folders = self.producer.folders().to_vec();
                self.library.due = Some(now + LOOK);
                self.library.rescan(folders, ctx);
            }
        }
    }
    /// Collects finished scans and downloads, and places what was dropped.
    fn browser_work(&mut self, ctx: &Context) {
        if self.recording.open || self.workspace.switched || !self.playing {
            self.library.guest = None;
        }
        if self.recording.open || self.workspace.switched || self.playing {
            // The transport took over the player.
            if let Some(preview) = &mut self.library.preview {
                preview.playing = false;
            }
        }
        if let Some((item, place)) = self.library.dropped.take() {
            self.browser_add(ctx, item, place);
        }
        if self.library.open {
            self.look_again(ctx);
            if let Some((began, found)) = &self.library.scanning {
                match found.try_recv() {
                    Ok(found) => {
                        // Large folders on a slow drive get longer pauses.
                        let pause = LOOK.max(began.elapsed() * 20);
                        self.library.due = Some(Instant::now() + pause);
                        self.library.scanning = None;
                        if self.library.found.as_ref() != Some(&found) {
                            self.library.found = Some(found);
                            self.library.stamp += 1;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => self.library.scanning = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        if let (Some(preview), Some(player)) = (&mut self.library.preview, &self.player) {
            preview.tick(player, ctx);
        }
        self.hear_back();
        let Some(job) = &self.library.pending else {
            return;
        };
        let loaded = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("The sound could not be read")),
        };
        let job = self.library.pending.take().unwrap();
        let (sample, bpm) = match loaded {
            Ok(loaded) => loaded,
            Err(e) => {
                self.library.error = format!("{e:#}");
                return;
            }
        };
        if let Item::Recording(i) = job.item
            && let Some(found) = &mut self.library.found
        {
            found.cached.insert(RECORDINGS[i].digest.into());
        }
        if job.project != self.workspace.id {
            self.library.error = "Project changed. Choose the sound again.".into();
        } else if let Some(place) = job.add {
            self.place_sound(&job.name, sample, bpm, place);
        } else if !self.recording.open {
            self.hear(job.item, &job.name, sample, bpm);
        }
    }
    /// Has a plug-in work in the background, to find its sounds or load one.
    fn ask_plugin(&mut self, ctx: &Context, uid: String, sound: Option<(String, plugins::Source)>) {
        let (tx, result) = mpsc::channel();
        let wake = ctx.clone();
        let class = uid.clone();
        std::thread::spawn(move || {
            let work = || match sound {
                Some((name, source)) => plugins::load_preset(&class, &name, &source).map(Some),
                None => {
                    let entry = plugins::lookup(&class).context("Plug-in unavailable")?;
                    let found = plugins::inspect(&entry.path)?;
                    let same = found.into_iter().find(|e| e.uid == class);
                    plugins::authorize(same.context("Plug-in unavailable")?)?;
                    Ok(None)
                }
            };
            let _ = tx.send(work());
            wake.request_repaint();
        });
        self.library.asking = Some(Asking {
            uid,
            project: self.workspace.id,
            channel: self.project.tracks.get(self.track).map(Track::channel_id),
            result,
        });
    }
    fn hear_back(&mut self) {
        let Some(job) = &self.library.asking else {
            return;
        };
        let result = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("The plug-in stopped")),
        };
        let job = self.library.asking.take().unwrap();
        let done = result.and_then(|preset| {
            let Some(preset) = preset else { return Ok(()) };
            ensure!(
                job.project == self.workspace.id,
                "Project changed. Choose the preset again."
            );
            let mut tracks = self.project.tracks.iter();
            let track = tracks
                .position(|t| Some(t.channel_id()) == job.channel)
                .context("Select a track first")?;
            self.use_preset(track, &job.uid, preset)
        });
        if let Err(e) = done {
            self.library.error = format!("{e:#}");
        }
    }
    fn add_pattern(&mut self, key: Option<PatternKey>, place: Place) {
        let mut at = (0, 0);
        let fallback = self.track;
        let done = self.arrange_edit(|p| {
            at = match key {
                Some(key) => edit::place_pattern(p, key, place.track, fallback, place.beat)?,
                None => edit::new_pattern(p, fallback, place.beat)?,
            };
            let c = &p.tracks[at.0].clips[at.1];
            Ok(format!("Added {} to {}", c.name, p.tracks[at.0].name))
        });
        if done {
            self.select(at.0, Some(at.1));
            self.dock = Dock::Editor;
        } else {
            self.library.error.clone_from(&self.status);
        }
    }
    /// Puts a sound on a track, reusing a recording the song already has.
    fn place_sound(&mut self, name: &str, sample: Arc<Sample>, bpm: Option<f32>, place: Place) {
        let mut at = (0, 0);
        let done = self.arrange_edit(|p| {
            let mut c = clip_of(p, name, &sample, place.beat, bpm);
            let known = p.samples.iter().position(|s| s.same_audio(&sample));
            c.sample = Some(known.unwrap_or(p.samples.len()));
            if known.is_none() {
                files::check_audio_room(p, sample.frames.len(), sample.encoded_len())?;
                p.samples.push(sample);
            }
            let room = place.track.filter(|&i| {
                p.tracks
                    .get(i)
                    .is_some_and(|t| t.sound == Sound::Audio && t.fits(c.start, c.length, None))
            });
            let i = match room {
                Some(i) => i,
                None => {
                    ensure!(
                        p.tracks.len() < MAX_TRACKS,
                        "This project has reached the {MAX_TRACKS}-track limit."
                    );
                    p.tracks.push(Track::new(name, Sound::Audio));
                    p.tracks.len() - 1
                }
            };
            p.tracks[i].clips.push(c);
            at = (i, p.tracks[i].clips.len() - 1);
            p.validate()?;
            Ok(format!("Added {name}"))
        });
        if done {
            self.select(at.0, Some(at.1));
            self.dock = Dock::Editor;
        } else {
            self.library.error.clone_from(&self.status);
        }
    }
    /// Plays a sound on its own, or on the next beat or bar of a playing song.
    fn hear(&mut self, item: Item, name: &str, sample: Arc<Sample>, bpm: Option<f32>) {
        let bpm = bpm.filter(|_| self.library.tempo);
        let beat = self.cursor_beat();
        let song = self.project.clock().bpm_at(f64::from(beat)) as f32;
        let mut preview = match Preview::new(item, name, sample.clone(), bpm, song) {
            Ok(mut preview) => {
                preview.song.tracks[0].volume_db = self.library.level;
                preview
            }
            Err(e) => {
                self.library.error = e.to_string();
                return;
            }
        };
        if !self.playing {
            self.open_player();
            if let Some(player) = &self.player {
                preview.transport(player, true);
            }
            self.library.preview = Some(preview);
            return;
        }
        if self.project.tracks.len() >= MAX_TRACKS || self.section.is_some() {
            self.library.error = "Stop the song to hear this sound.".into();
            return;
        }
        let start = self.next_entry(beat, song, bpm.is_some());
        let clip = clip_of(&self.project, name, &sample, start, bpm);
        self.library.preview = Some(preview);
        self.library.guest = Some(Guest { sample, clip });
        self.refresh_playback();
    }
    /// Loops come in on a bar and hits on a beat, late enough to be rendered.
    fn next_entry(&self, beat: f32, bpm: f32, bar: bool) -> f32 {
        let meter = &self.project.meter;
        let soon = beat + 0.25 * bpm / 60.;
        let first = meter.bar_start(meter.bar_at(soon));
        let next = if bar {
            meter.bar_end(meter.bar_at(soon))
        } else {
            first + (soon - first).ceil()
        };
        let p = &self.project;
        if p.repeat && beat < p.loop_end && next >= p.loop_end {
            p.loop_start
        } else {
            next
        }
    }
    fn fetch(&mut self, ctx: &Context, item: Item, add: Option<Place>) {
        let name = match &item {
            Item::Recording(i) => RECORDINGS[*i].name.to_owned(),
            Item::Take(i) => {
                let clips = self.project.tracks.iter().flat_map(|t| &t.clips);
                clips
                    .filter(|c| c.sample == Some(*i))
                    .map(|c| c.name.clone())
                    .next()
                    .unwrap_or_else(|| "Recording".into())
            }
            Item::File(path) => path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            _ => return,
        };
        let known = match &item {
            Item::Take(i) => self.project.samples.get(*i).cloned(),
            _ => None,
        };
        let (tx, result) = mpsc::channel();
        let wake = ctx.clone();
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        let (source, title) = (item.clone(), name.clone());
        std::thread::spawn(move || {
            let load = || -> Result<Loaded> {
                let sample = match &source {
                    Item::Recording(i) => {
                        // Library recordings are single notes and hits.
                        let gone = || alive.strong_count() == 0;
                        return Ok((sample_sources::load(&RECORDINGS[*i], &gone)?, None));
                    }
                    Item::File(path) => Sample::decode(
                        files::read_limited(path, files::MAX_FILE / 2)?,
                        files::MAX_FRAMES,
                    )?,
                    _ => known.context("This recording is no longer in the song")?,
                };
                let bpm = loop_tempo(&title, &sample);
                Ok((sample, bpm))
            };
            let _ = tx.send(load());
            wake.request_repaint();
        });
        self.library.pending = Some(Fetch {
            _token: token,
            item,
            name,
            add,
            project: self.workspace.id,
            result,
        });
    }
    /// A click: hear it, or stop hearing it.
    fn browser_hear(&mut self, ctx: &Context, item: Item) {
        self.library.error.clear();
        if self.recording.open || !item.audible() {
            return;
        }
        let same = self
            .library
            .preview
            .as_ref()
            .is_some_and(|p| p.item == item);
        if self.library.dismiss_guest() {
            self.refresh_playback();
            if same {
                return;
            }
        }
        if let (Some(preview), Some(player)) = (&mut self.library.preview, &self.player) {
            if same && !self.playing {
                self.library.pending = None;
                preview.transport(player, !preview.playing);
                return;
            }
            preview.transport(player, false);
        }
        self.fetch(ctx, item, None);
    }
    /// Puts something in the song, or opens it.
    fn browser_add(&mut self, ctx: &Context, item: Item, place: Place) {
        self.library.error.clear();
        let result = match item {
            Item::Recording(_) | Item::Take(_) => {
                self.fetch(ctx, item, Some(place));
                Ok(())
            }
            Item::File(path) if is_midi(&path) => self.import_at(vec![path], place),
            Item::File(_) => {
                self.fetch(ctx, item, Some(place));
                Ok(())
            }
            Item::Project(path) => {
                self.dropped = Some(path);
                self.queue(Action::Open);
                Ok(())
            }
            Item::Voice(sound) => {
                self.add_track(sound);
                Ok(())
            }
            Item::Preset(name, fx, _) => {
                let i = self.track;
                self.arrange_edit(|p| {
                    let t = p.tracks.get_mut(i).context("Select a track first")?;
                    t.fx = *fx;
                    Ok(format!("{name} on {}", t.name))
                });
                Ok(())
            }
            Item::Plugin(uid) => self.insert_plugin(&uid),
            Item::Sound(uid, name, source) => {
                self.ask_plugin(ctx, uid, Some((name, source)));
                Ok(())
            }
            Item::Window(uid) => self.show_window(ctx, &uid),
            Item::AskSounds(uid) => {
                self.ask_plugin(ctx, uid, None);
                Ok(())
            }
            Item::Pattern(key) => {
                self.add_pattern(Some(key), place);
                Ok(())
            }
            Item::Rack(id) => {
                self.add_rack_pattern(id, place.beat);
                Ok(())
            }
            Item::NewPattern => {
                self.add_pattern(None, place);
                Ok(())
            }
            Item::SavePreset => self.save_preset(),
            Item::AddFolder => {
                let ctx = ctx.clone();
                self.ask_path(Dialog::folder(), move |s, folder| {
                    s.add_folder(folder, &ctx);
                    Ok(())
                });
                Ok(())
            }
        };
        if let Err(e) = result {
            self.library.error = format!("{e:#}");
        }
    }
    fn add_folder(&mut self, folder: PathBuf, ctx: &Context) {
        let mut folders = self.producer.folders().to_vec();
        if folders.contains(&folder) {
            return;
        }
        if folders.len() >= MAX_FOLDERS {
            self.library.error = format!("The browser holds up to {MAX_FOLDERS} folders.");
            return;
        }
        self.library
            .unfolded
            .extend(["Files".into(), format!("file:{}", folder.display())]);
        folders.push(folder);
        self.producer.set_folders(folders.clone());
        self.library.rescan(folders, ctx);
    }
    fn browser_body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.projects.recent.refresh_titles(&ctx);
        self.name_preset(&ctx);
        let lib = &mut self.library;
        ui.add(input_box(
            TextEdit::singleline(&mut lib.query)
                .desired_width(f32::INFINITY)
                .hint_text(RichText::new("Search sounds, files and presets").color(DIM)),
            true,
        ));
        let along = lib.guest.as_ref().map(|g| {
            let at = self.scrubbing.unwrap_or(self.beat);
            (at - g.clip.start) / g.clip.length
        });
        let blocked = self.recording.open;
        // Without a transport of its own the deck asks for the usual click.
        let player = self.player.as_ref().filter(|_| !self.playing);
        let again = lib.deck(ui, player, blocked, along);
        let again = again.then(|| lib.preview.as_ref().map(|p| p.item.clone()));
        let mut louder = false;
        ui.horizontal(|ui| {
            ui.add(switch(&mut lib.tempo, "Match tempo", MINT))
                .on_hover_text("Loops follow the tempo of the song");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let level = &mut lib.level;
                louder = preview_level(ui, level);
                label(ui, "Volume");
                let first = lib.found.is_none() && lib.scanning.is_some();
                if first || lib.pending.is_some() || lib.asking.is_some() {
                    ui.spinner();
                }
            });
        });
        if !lib.error.is_empty() {
            ui.colored_label(AMBER, &lib.error);
        }
        let recent = &self.projects.recent;
        lib.build(&self.project, recent.paths(), |path| {
            recent.titles.get(path).cloned().unwrap_or_else(|| {
                let name = path.file_stem().unwrap_or_default();
                name.to_string_lossy().into_owned()
            })
        });
        if lib.rows.is_empty() {
            label(ui, "No matches. Try guitar, kick or piano.");
        }
        let mut act = again.flatten().map(|item| (item, false));
        let mut fold = None;
        let mut forget = None;
        let mut delete = None;
        let mut show = None;
        let mut rename = None;
        let mut drop_pattern = None;
        let mut open = None;
        let mut keep = None;
        let mut naming = None;
        let selected = self
            .project
            .tracks
            .get(self.track)
            .and_then(|t| t.clips.get(self.clip?))
            .and_then(|c| lib.phrases.key(c));
        // The sounds in use on the selected track.
        let on: Vec<_> = self
            .project
            .tracks
            .get(self.track)
            .into_iter()
            .flat_map(|t| t.inserts.iter())
            .map(|s| (s.uid.clone(), s.preset.as_ref().map(|p| p.name.clone())))
            .collect();
        ui.spacing_mut().scroll = style::ScrollStyle::solid();
        ui.spacing_mut().item_spacing.y = 0.;
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(key) = lib.reveal.take()
            && let Some(at) = lib
                .rows
                .iter()
                .position(|r| matches!(&r.kind, Kind::Head { key: k, .. } if *k == key))
        {
            area = area.vertical_scroll_offset(at as f32 * 27.);
        }
        area.show_rows(ui, 27., lib.rows.len(), |ui, range| {
            for i in range {
                let row = &lib.rows[i];
                let heard = match &row.kind {
                    Kind::Leaf(Item::Sound(uid, name, _)) => {
                        on.iter().any(|(u, n)| u == uid && n.as_ref() == Some(name))
                    }
                    Kind::Leaf(Item::Pattern(key)) => selected == Some(*key),
                    Kind::Leaf(item) => lib.preview.as_ref().is_some_and(|p| p.item == *item),
                    Kind::Head { .. } | Kind::Away(_) => false,
                };
                let kept = match &row.kind {
                    Kind::Leaf(item) => lib.keep.get(item),
                    _ => None,
                };
                let favorite = kept.is_some_and(|k| k.favorite);
                let hit = draw_row(ui, i, row, heard, favorite, lib.found.as_ref());
                match &row.kind {
                    Kind::Head { key, root, .. } => {
                        if hit.row.clicked() {
                            fold = Some(key.clone());
                        }
                        if let Some(root) = root {
                            hit.row.context_menu(|ui| {
                                if menu_item(ui, "Scan again", None) {
                                    forget = Some((root.clone(), false));
                                }
                                if menu_item(ui, "Remove from browser", None) {
                                    forget = Some((root.clone(), true));
                                }
                            });
                        }
                    }
                    Kind::Away(key) => {
                        crate::skin::context_menu(&hit.row, |ui| {
                            if menu_item(ui, "Remove from favorites", None) {
                                keep = Some(Kept::Forget(key.clone()));
                            }
                        });
                        hit.row.on_hover_text(
                            "Its file or plug-in isn’t here now. It works again when it is back.",
                        );
                    }
                    Kind::Leaf(item) => {
                        let star = |on| Kept::Star(item.clone(), row.name.clone(), on);
                        if hit.star {
                            keep = Some(star(!favorite));
                        }
                        // A preset is heard on the plug-in that is already there.
                        let there =
                            matches!(item, Item::Sound(uid, ..) if on.iter().any(|o| o.0 == *uid));
                        if hit.add
                            || ((item.command() || there) && hit.row.clicked())
                            || (hit.row.double_clicked() && !item.audible())
                        {
                            act = Some((item.clone(), true));
                        } else if hit.row.clicked() && item.audible() {
                            act = Some((item.clone(), false));
                        }
                        if let Item::Rack(id) = item
                            && hit.row.clicked()
                            && !hit.row.double_clicked()
                        {
                            open = Some(*id);
                        }
                        if let Item::Pattern(key) = item {
                            let one = lib.phrases.all.iter().find(|p| p.key == *key);
                            let first = one.and_then(|p| p.first);
                            if hit.row.clicked() && !hit.row.double_clicked() {
                                show = first;
                            }
                            crate::skin::context_menu(&hit.row, |ui| {
                                crate::editor::context::submenu(ui, "Rename…", |ui| {
                                    let mut name = row.name.clone();
                                    let r = field(ui, &mut name, 180., 60);
                                    if r.changed() {
                                        rename = Some((*key, name));
                                    }
                                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                        ui.close();
                                    }
                                });
                                let reason = first.map(|_| "Remove its clips from the song first");
                                if menu_item(ui, "Delete pattern", reason) {
                                    drop_pattern = Some(*key);
                                }
                            });
                        }
                        if item.placeable() {
                            hit.row.dnd_set_drag_payload(item.clone());
                        }
                        if keep::key(item).is_some() {
                            crate::skin::context_menu(&hit.row, |ui| {
                                let name = if favorite {
                                    "Remove from favorites"
                                } else {
                                    "Add to favorites"
                                };
                                if menu_item(ui, name, None) {
                                    keep = Some(star(!favorite));
                                }
                                crate::editor::context::submenu(ui, "Tags…", |ui| {
                                    let id = Id::new(("tags", keep::key(item)));
                                    let saved =
                                        || kept.map(|k| k.tags.join(", ")).unwrap_or_default();
                                    let mut typed =
                                        ui.data(|d| d.get_temp(id)).unwrap_or_else(saved);
                                    let r = field(ui, &mut typed, 220., 200)
                                        .on_hover_text("Separate tags with commas");
                                    label(ui, "Such as warm, dry, 808");
                                    ui.data_mut(|d| d.insert_temp(id, typed.clone()));
                                    if r.changed() {
                                        let name = row.name.clone();
                                        keep = Some(Kept::Tags(item.clone(), name, typed));
                                    }
                                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                        ui.close();
                                    }
                                });
                                if let Item::Preset(name, _, Some(path)) = item {
                                    if menu_item(ui, "Rename…", None) {
                                        naming = Some(presets::Naming::rename(name, path.clone()));
                                    }
                                    if menu_item(ui, "Delete preset", None) {
                                        delete = Some((name.clone(), path.clone()));
                                    }
                                }
                            });
                        }
                        if hit.row.dragged() && item.placeable() {
                            carry(ui, &row.name);
                        }
                    }
                }
            }
        });
        if let Some(key) = fold {
            if !lib.unfolded.remove(&key) {
                lib.unfolded.insert(key);
            }
            lib.stamp += 1;
        }
        if let Some(change) = keep {
            let result = match change {
                Kept::Forget(key) => lib.keep.forget(&key),
                Kept::Star(item, name, on) => lib.keep.change(&item, &name, |k| k.favorite = on),
                Kept::Tags(item, name, typed) => lib
                    .keep
                    .change(&item, &name, |k| k.tags = keep::tags(&typed)),
            };
            if let Err(e) = result {
                lib.error = e.to_string();
            }
            lib.stamp += 1;
        }
        if naming.is_some() {
            lib.naming = naming;
        }
        if louder {
            let level = lib.level;
            if let Some(preview) = &mut lib.preview {
                preview.song.tracks[0].volume_db = level;
                if preview.playing
                    && let Some(player) = &self.player
                {
                    player.update(&preview.song, preview.cursor, true);
                }
            }
            if lib.guest.is_some() {
                self.refresh_playback();
            }
        }
        if let Some((i, j)) = show {
            self.select(i, Some(j));
            self.dock = Dock::Editor;
        }
        if let Some(id) = open {
            self.open_rack_pattern(id);
        }
        if let Some((key, name)) = rename {
            self.arrange_edit(|p| {
                edit::rename_pattern(p, key, &name)?;
                Ok(format!("Renamed to {name}"))
            });
        }
        if let Some(key) = drop_pattern {
            self.arrange_edit(|p| {
                edit::forget_pattern(p, key);
                Ok("Deleted the pattern".into())
            });
        }
        if let Some((name, path)) = delete {
            self.status = match std::fs::remove_file(&path) {
                Ok(()) => format!("Deleted {name}"),
                Err(e) => e.to_string(),
            };
            forget = Some((PathBuf::new(), false));
        }
        if let Some((root, remove)) = forget {
            let mut folders = self.producer.folders().to_vec();
            if remove {
                folders.retain(|f| *f != root);
                self.producer.set_folders(folders.clone());
            }
            self.library.rescan(folders, &ctx);
        }
        if let Some((item, add)) = act {
            if add {
                let mut beat = self.cursor_beat();
                if matches!(item, Item::Pattern(_)) {
                    beat = self
                        .arrange_grid()
                        .snap(&self.project.meter, 0., beat)
                        .max(0.);
                }
                let place = Place { beat, track: None };
                self.browser_add(&ctx, item, place);
            } else {
                self.browser_hear(&ctx, item);
            }
        }
    }
}

/// A change to what is kept about a sound.
enum Kept {
    Star(Item, String, bool),
    Tags(Item, String, String),
    Forget(String),
}

/// How loud previews are. The sound keeps its own level in the song.
fn preview_level(ui: &mut Ui, level: &mut f32) -> bool {
    let (r, hit) = ui.allocate_exact_size(vec2(84., 23.), Sense::click_and_drag());
    let rail = r.shrink2(vec2(6., 0.));
    let (low, high) = (*LEVELS.start(), *LEVELS.end());
    let share = |db: f32| (db - low) / (high - low);
    let at = share(*level);
    let next = travel(&hit, at, rail.left(), rail.width(), false, share(0.));
    if next != at {
        *level = low + next * (high - low);
    }
    let active = hit.hovered() || hit.dragged() || hit.has_focus();
    slider_thumb(ui.painter(), rail, next, ACCENT, active, false);
    hit.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(*level), "Preview volume"));
    hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text(format!(
            "Preview volume {level:.1} dB · Only for listening here · Double-click for 0 dB"
        ));
    next != at
}

/// The name of what is being dragged, next to the pointer.
fn carry(ui: &Ui, name: &str) {
    let Some(at) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    let p = ui
        .ctx()
        .layer_painter(LayerId::new(Order::Tooltip, Id::new("browser drag")));
    let g = p.layout_no_wrap(name.to_owned(), bold(12.5), FG);
    let r = Rect::from_min_size(at + vec2(12., 8.), g.size() + vec2(18., 10.));
    p.rect_filled(r, 5., RAISED);
    p.galley(ink_origin(&g, r.center(), Align::Center), g, FG);
}

struct RowHit {
    row: Response,
    add: bool,
    star: bool,
}
fn draw_row(
    ui: &mut Ui,
    i: usize,
    row: &Row,
    heard: bool,
    favorite: bool,
    found: Option<&Found>,
) -> RowHit {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
    let id = ui.id().with(("browser row", i));
    let sense = match &row.kind {
        Kind::Leaf(item) if item.placeable() => Sense::click_and_drag(),
        _ => Sense::click(),
    };
    let hit = ui
        .interact(r, id, sense)
        .on_hover_cursor(CursorIcon::PointingHand);
    let kind = match &row.kind {
        Kind::Leaf(_) => "sound",
        _ => "folder",
    };
    let label = format!("{} · {kind}", row.name);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
    let p = ui.painter();
    let over = ui.rect_contains_pointer(r);
    if heard || over {
        let fill = Color32::from_white_alpha(if heard { 20 } else { 11 });
        p.rect_filled(r.shrink2(vec2(0., 1.)), 4., fill);
    }
    let left = r.left() + 6. + 14. * f32::from(row.depth);
    let mid = r.center().y;
    let mut right = r.right() - 8.;
    let mut add = false;
    let mut star = false;
    match &row.kind {
        Kind::Away(_) => icon(p, pos2(left + 7., mid), Icon::AudioFile, BORDER),
        Kind::Head { open, count, .. } => {
            let c = pos2(left + 5., mid);
            let points = if *open {
                [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
            } else {
                [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
            };
            p.line(points.map(|v| c + v).to_vec(), Stroke::new(1.8_f32, DIM));
            let count = count.to_string();
            let g = p.layout_no_wrap(count, FontId::proportional(11.5), DIM);
            right -= g.size().x;
            p.galley(ink_origin(&g, pos2(right, mid), Align::Min), g, DIM);
        }
        Kind::Leaf(item) => {
            let glyph = match item {
                Item::Recording(_) | Item::Take(_) => Icon::AudioFile,
                Item::File(path) if is_midi(path) => Icon::Music,
                Item::File(_) => Icon::AudioFile,
                Item::Project(_) => Icon::File,
                Item::Preset(..) => Icon::Sliders,
                Item::Voice(sound) => Icon::Instrument(*sound),
                Item::Plugin(_) | Item::Sound(..) => Icon::Sliders,
                Item::Pattern(_) => Icon::Music,
                Item::Rack(_) => Icon::Tracks,
                Item::AskSounds(_) => Icon::Search,
                Item::Window(_) => Icon::Expand,
                Item::SavePreset | Item::AddFolder | Item::NewPattern => Icon::Plus,
            };
            // A recording that is not here yet downloads first.
            let away = match item {
                Item::Recording(i) => {
                    let r = &RECORDINGS[*i];
                    r.id != "guitar-e3" && found.is_none_or(|f| !f.cached.contains(r.digest))
                }
                _ => false,
            };
            let ink = if heard { MINT } else { DIM };
            icon(p, pos2(left + 7., mid), glyph, ink);
            if over && !item.command() {
                let hint = match item {
                    Item::Project(_) => "Open",
                    Item::Preset(..) | Item::Plugin(_) | Item::Sound(..) => {
                        "Use on the selected track"
                    }
                    Item::Voice(_) => "Add a track",
                    Item::Pattern(_) | Item::Rack(_) => "Add a linked copy at the playhead",
                    _ => "Add at the playhead",
                };
                let key = Rect::from_center_size(pos2(r.right() - 15., mid), vec2(24., 23.));
                let plus = ui
                    .interact(key, id.with("add"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let face = quiet_face(ui.painter(), key, &plus, false);
                icon(ui.painter(), face.center(), Icon::Plus, FG);
                plus.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
                add = plus.on_hover_text(hint).clicked();
                right -= 24.;
            } else if away {
                icon(
                    p,
                    pos2(right - 6., mid),
                    Icon::Import,
                    DIM.gamma_multiply(0.7),
                );
                right -= 18.;
            }
            if (over || favorite) && keep::key(item).is_some() {
                let key = Rect::from_center_size(pos2(right - 7., mid), vec2(22., 23.));
                let hint = if favorite {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                };
                let hit = ui
                    .interact(key, id.with("star"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let ink = if favorite {
                    AMBER
                } else if hit.hovered() {
                    FG
                } else {
                    DIM
                };
                icon(ui.painter(), key.center(), Icon::Bookmark, ink);
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
                star = hit.on_hover_text(hint).clicked();
                right -= 24.;
            }
        }
    }
    let head = matches!(row.kind, Kind::Head { .. });
    let font = if head && row.depth == 0 {
        bold(13.)
    } else {
        FontId::proportional(13.)
    };
    let x = left + if head { 16. } else { 21. };
    if !row.note.is_empty() {
        let font = FontId::proportional(11.5);
        let width = |s: &str| {
            let g = ui.painter().layout_no_wrap(s.to_owned(), font.clone(), DIM);
            g.size().x
        };
        // The name has the first say on the room there is.
        let room = (right - x - 14. - width(&row.name) * 13. / 11.5).max((right - x) * 0.3);
        let w = width(&row.note).min(room);
        right -= w;
        super::thread_browser::clipped(
            ui.painter(),
            pos2(right, mid),
            w + 1.,
            &row.note,
            font,
            DIM,
        );
        right -= 4.;
    }
    super::thread_browser::clipped(
        ui.painter(),
        pos2(x, mid),
        right - x - 6.,
        &row.name,
        font,
        if matches!(row.kind, Kind::Away(_)) {
            DIM
        } else {
            FG
        },
    );
    RowHit {
        row: hit,
        add,
        star,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicks on every beat, with a louder first beat in each bar.
    fn beat_loop(bpm: f32, beats: usize) -> Sample {
        let rate = 48_000;
        let step = 60. / bpm;
        let n = (beats as f32 * step * rate as f32).round() as usize;
        let mut frames = vec![[0.; 2]; n];
        for b in 0..beats * 2 {
            let at = (b as f32 * step * 0.5 * rate as f32) as usize;
            let loud = if b % 8 == 0 {
                0.9
            } else if b % 2 == 0 {
                0.6
            } else {
                0.25
            };
            for k in 0..2400.min(n - at) {
                let t = k as f32 / rate as f32;
                let v = loud * (-t * 90.).exp() * (t * 1400. * std::f32::consts::TAU).sin();
                frames[at + k] = [v; 2];
            }
        }
        Arc::try_unwrap(Sample::from_frames(frames, rate).unwrap())
            .ok()
            .unwrap()
    }

    #[test]
    fn a_loop_tells_its_tempo_and_a_hit_does_not() {
        for (bpm, beats) in [(90., 8), (124., 16), (140., 8)] {
            let found = loop_tempo("break", &beat_loop(bpm, beats)).unwrap_or_default();
            // Half and double time fill the same bars.
            let octave = (found / bpm).log2();
            assert!((octave - octave.round()).abs() < 0.01, "{bpm}: {found}");
        }
        let hit = beat_loop(120., 1);
        assert_eq!(loop_tempo("kick", &hit), None);
        let uneven = beat_loop(120., 7);
        assert_eq!(loop_tempo("phrase", &uneven), None, "not whole bars");
        let eight = beat_loop(100., 8);
        for name in ["Top_100bpm", "Top 100 BPM", "bpm100 top"] {
            assert!(
                (loop_tempo(name, &eight).unwrap() - 100.).abs() < 0.1,
                "{name}"
            );
        }
    }

    #[test]
    fn a_dropped_loop_takes_the_song_tempo_and_a_free_track() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
        let tracks = s.project.tracks.len();
        let sample = Arc::new(beat_loop(100., 8));
        let at = |beat, track| Place { beat, track };
        s.place_sound("Top", sample.clone(), Some(100.), at(4., None));
        assert_eq!(s.project.tracks.len(), tracks + 1);
        let c = &s.project.tracks[tracks].clips[0];
        assert_eq!((c.start, c.length.round()), (4., 8.));
        assert_eq!(c.time.source_bpm, Some(100.));
        s.place_sound("Top", sample.clone(), Some(100.), at(16., Some(tracks)));
        assert_eq!(s.project.tracks[tracks].clips.len(), 2);
        assert_eq!(s.project.samples.len(), 1, "one recording, used twice");
        // It is taken there, so the sound gets its own track.
        s.place_sound("Top", sample, Some(100.), at(17., Some(tracks)));
        assert_eq!(s.project.tracks.len(), tracks + 2);
        s.project.validate().unwrap();
    }

    #[test]
    fn patterns_go_in_from_the_browser_and_stay_after_their_clips() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.library.unfolded.insert("Patterns".into());
        let clips = |s: &Studio| -> usize { s.project.tracks.iter().map(|t| t.clips.len()).sum() };
        let shown = |s: &mut Studio| -> Vec<(String, String, Item)> {
            let p = s.project.clone();
            s.library.build(&p, &[], |_| String::new());
            s.library
                .rows
                .iter()
                .filter_map(|r| match &r.kind {
                    Kind::Leaf(item @ Item::Pattern(_)) => {
                        Some((r.name.clone(), r.note.clone(), item.clone()))
                    }
                    _ => None,
                })
                .collect()
        };
        let before = clips(&s);
        let first = shown(&mut s)[0].clone();
        let place = Place {
            beat: 64.,
            track: None,
        };
        s.browser_add(&ctx, first.2.clone(), place);
        assert_eq!(clips(&s), before + 1, "{}", s.status);
        let c = s.selected().unwrap().clone();
        assert!(c.start == 64. && c.link.is_some());
        assert!(shown(&mut s)[0].1.contains('×'));
        // An audio track takes no notes.
        let audio = s.project.tracks.len();
        s.project.tracks.push(Track::new("Voice", Sound::Audio));
        assert!(!first.2.suits(&s.project.tracks[audio]));
        assert!(first.2.suits(&s.project.tracks[0]));

        s.select(0, None);
        s.browser_add(&ctx, Item::NewPattern, place);
        let c = s.selected().unwrap().clone();
        assert!(c.notes.is_empty() && c.name == "Pattern 1", "{}", s.status);
        assert!(shown(&mut s).iter().any(|p| p.0 == "Pattern 1"));
        // The filter reads the track too.
        s.library.query = "pattern 1".into();
        assert_eq!(shown(&mut s).len(), 1);
        s.project.validate().unwrap();
    }

    #[test]
    fn plugin_presets_have_their_own_shelf() {
        // Tests share one list of plug-ins, and another adds the first in it.
        let uid = "ABCDEF0123456789ABCDEF0123456789";
        let program = |index: i32, name: &str| plugins::Program {
            unit: 0,
            index,
            name: name.into(),
        };
        plugins::authorize(Arc::new(plugins::Entry {
            path: std::env::current_dir().unwrap().join("Shelf.vst3"),
            uid: uid.into(),
            name: "Zone synth".into(),
            instrument: true,
            controls: vec![],
            programs: Some(vec![program(0, "Glass"), program(1, "Rubber")]),
        }))
        .unwrap();
        let mut lib = Library::default();
        lib.show_presets(uid);
        lib.build(&Project::demo(), &[], |_| String::new());
        let at = |name: &str| lib.rows.iter().position(|r| r.name == name);
        let shelf = at("Zone synth").unwrap();
        assert_eq!(at("Glass"), Some(shelf + 1));
        assert_eq!(at("Rubber"), Some(shelf + 2));
        lib.query = "zone rub".into();
        lib.build(&Project::demo(), &[], |_| String::new());
        let leaf = lib.rows.iter().filter(|r| matches!(r.kind, Kind::Leaf(_)));
        assert_eq!(leaf.map(|r| &r.name).collect::<Vec<_>>(), ["Rubber"]);
    }

    #[test]
    fn a_preview_joins_the_song_on_the_bar_without_changing_it() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
        s.project.repeat = false;
        assert_eq!(s.next_entry(1., 120., true), 4.);
        assert_eq!(s.next_entry(3.8, 120., true), 8., "too late for bar 2");
        assert_eq!(s.next_entry(1.1, 120., false), 2.);
        s.project.repeat = true;
        (s.project.loop_start, s.project.loop_end) = (4., 8.);
        assert_eq!(s.next_entry(5., 120., true), 4.);
        let sample = Arc::new(beat_loop(100., 8));
        let clip = clip_of(&s.project, "Top", &sample, 4., Some(100.));
        let before = s.project.clone();
        s.project.tracks[0].solo = true;
        s.library.guest = Some(Guest { sample, clip });
        let song = s.library.with_guest(&s.project).unwrap();
        song.validate().unwrap();
        assert_eq!(song.tracks.len(), before.tracks.len() + 1);
        assert!(song.tracks.last().unwrap().solo);
        // Its own volume is only for listening.
        s.library.level = -12.;
        let song = s.library.with_guest(&s.project).unwrap();
        assert_eq!(song.tracks.last().unwrap().volume_db, -12.);
        let place = Place {
            beat: 0.,
            track: None,
        };
        let sample = Arc::new(beat_loop(100., 8));
        let own = s.project.clone();
        s.place_sound("Top", sample, Some(100.), place);
        let t = s.project.tracks.iter().find(|t| t.name == "Top").unwrap();
        let usual = Track::new("Top", Sound::Audio).volume_db;
        assert_eq!((t.volume_db, t.clips[0].gain_db), (usual, 0.));
        s.project = own;
        assert_eq!(s.project.tracks.len(), before.tracks.len());
        assert!(s.library.dismiss_guest() && s.library.with_guest(&s.project).is_none());
    }

    #[test]
    fn the_tree_folds_and_searches_files_and_recordings() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("Drums/Loops");
        std::fs::create_dir_all(&deep).unwrap();
        for name in [
            "Drums/Loops/dusty.wav",
            "Drums/kick.wav",
            "note.txt",
            "air.mid",
        ] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let ctx = Context::default();
        let mut lib = Library::default();
        lib.rescan(vec![dir.path().to_owned()], &ctx);
        let p = Project::demo();
        let names =
            |lib: &Library| -> Vec<String> { lib.rows.iter().map(|r| r.name.clone()).collect() };
        lib.build(&p, &[], |_| String::new());
        let shown = names(&lib);
        assert!(shown.contains(&"Recordings".to_owned()));
        assert!(!shown.contains(&"Drums".to_owned()), "folders start closed");
        lib.unfolded
            .insert(format!("file:{}", dir.path().display()));
        lib.stamp += 1;
        lib.build(&p, &[], |_| String::new());
        let shown = names(&lib);
        assert!(shown.contains(&"Drums".to_owned()) && shown.contains(&"air.mid".to_owned()));
        assert!(!shown.contains(&"note.txt".to_owned()));
        assert!(!shown.contains(&"dusty.wav".to_owned()));
        lib.query = "dusty".into();
        lib.build(&p, &[], |_| String::new());
        let leaf = lib.rows.iter().filter(|r| matches!(r.kind, Kind::Leaf(_)));
        assert_eq!(leaf.map(|r| &r.name).collect::<Vec<_>>(), ["dusty.wav"]);
        // A file that arrives later is there after the next look, and tags find it.
        let late = dir.path().join("Drums").join("late.wav");
        std::fs::write(&late, b"").unwrap();
        lib.rescan(vec![dir.path().to_owned()], &ctx);
        let item = Item::File(late);
        lib.keep
            .change(&item, "late.wav", |k| {
                k.favorite = true;
                k.tags = keep::tags("Dusty, 808");
            })
            .unwrap();
        lib.stamp += 1;
        lib.build(&p, &[], |_| String::new());
        let leaf = lib.rows.iter().filter(|r| matches!(r.kind, Kind::Leaf(_)));
        assert_eq!(
            leaf.map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["dusty.wav", "late.wav"]
        );
        lib.query.clear();
        lib.build(&p, &[], |_| String::new());
        assert_eq!(names(&lib)[..2], ["Favorites", "late.wav"]);
        lib.query = "guitar e3".into();
        lib.build(&p, &[], |_| String::new());
        assert!(lib.rows.iter().any(|r| r.name == "Electric guitar E3"));
        lib.query = "zzzz".into();
        lib.build(&p, &[], |_| String::new());
        assert!(lib.rows.is_empty());
    }
}
