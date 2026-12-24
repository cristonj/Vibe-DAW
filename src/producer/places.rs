//! Everywhere Vibe can take someone, and every control it can point at. Producer,
//! highlights, tours and Find any action all read this one list.
use super::*;
use serde_json::{Value, json};
use std::sync::LazyLock;

macro_rules! places {
    ($($place:ident $name:literal $title:literal $said:literal $words:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Place { $($place),* }
        impl Place {
            pub const ALL: &'static [Self] = &[$(Self::$place),*];
            /// What Producer calls it.
            pub fn name(self) -> &'static str { match self { $(Self::$place => $name),* } }
            /// What people read.
            pub fn title(self) -> &'static str { match self { $(Self::$place => $title),* } }
            /// Inside a sentence, after "in".
            pub fn said(self) -> &'static str { match self { $(Self::$place => $said),* } }
            /// Other words people look for.
            pub fn words(self) -> &'static str { match self { $(Self::$place => $words),* } }
        }
    };
}
places! {
    TopBar "top_bar" "Top bar" "the top bar" "transport play tempo";
    Arrangement "arrangement" "Arrangement" "the arrangement" "timeline tracks clips song";
    PianoRoll "piano_roll" "Piano roll" "the piano roll" "notes editor midi drums steps audio clip";
    Rack "rack" "Rack" "the rack" "channel rack step sequencer patterns beats";
    Mixer "mixer" "Mixer" "the mixer" "volume pan faders levels sends routing";
    Automation "automation" "Automation" "automation" "envelope curve lane";
    Lyrics "lyrics" "Notes & lyrics" "the lyrics" "words markers cues";
    Producer "producer" "Producer" "Producer" "chat ai assistant message";
    Threads "threads" "Threads" "the threads" "conversations chats";
    Browser "browser" "Browser" "the browser" "sounds samples loops presets library files";
    FileMenu "file_menu" "File menu" "the File menu" "open save import";
    ExportMenu "export_menu" "Export menu" "the Export menu" "midi stems wav";
    ClipMenu "clip_menu" "Clip menu" "the Clip menu" "clip name start length";
    ToolsMenu "tools_menu" "Tools menu" "the Tools menu" "quantize humanize strum arpeggio transpose";
    Speakers "speakers" "Speakers and metering" "the volume menu" "master volume loudness";
    SongKey "song_key" "Song key" "the song's key" "scale minor major";
    TimeSignature "time_signature" "Time signature" "the time signature" "meter 4/4 3/4";
    Effects "effects" "Effects" "the track's effects" "eq compressor gate limiter reverb delay";
    MasterEffects "master_effects" "Master effects" "the master effects" "mastering loudness limiter";
    Instrument "instrument" "Instrument" "the track's instrument" "synth sound sampler tone";
    Plugins "plugins" "VST 3 plug-ins" "the track's plug-ins" "vst inserts";
    Find "find" "Find and replace" "Find and replace" "search clip bar jump";
    History "history" "History" "the history" "versions checkpoints log undo";
    Projects "projects" "Projects" "Projects" "songs open recent cloud share";
    Export "export" "Export audio" "Export" "render bounce mp3 wav flac";
    SheetMusic "sheet_music" "Sheet music" "the sheet music" "score notation tab chords print";
    Teleprompter "teleprompter" "Teleprompter" "the teleprompter" "prompter lyrics karaoke";
    RecordAudio "recording" "Record audio" "the recorder" "microphone take input";
    RecordMidi "record_midi" "Record MIDI" "the MIDI recorder" "keyboard notes take";
    Actions "actions" "Find any action" "Find any action" "command palette search";
    ControlSounds "control_sounds" "Control sounds" "Control sounds" "click feedback";
    Credits "credits" "Credits" "Credits" "version licenses";
    General "settings" "Settings · General" "Settings, General" "preferences options workspace";
    AudioMidi "settings_audio" "Settings · Audio & MIDI" "Settings, Audio & MIDI" "device output input latency buffer keyboard controller";
    Editing "settings_editing" "Settings · Editing" "Settings, Editing" "defaults snap";
    Shortcuts "settings_shortcuts" "Settings · Shortcuts" "Settings, Shortcuts" "keys keyboard";
    Behavior "settings_producer" "Settings · Behavior" "Settings, Behavior" "producer listen web wishes";
    Providers "settings_providers" "Settings · Providers" "Settings, Providers" "sign in account claude codex chatgpt gemini login";
    Usage "settings_usage" "Settings · Usage" "Settings, Usage" "limits tokens plan";
    Files "settings_files" "Settings · Files & sharing" "Settings, Files & sharing" "folder backup github phone";
    About "settings_about" "Settings · Updates & about" "Settings, Updates & about" "version update tour";
}
impl Place {
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase().replace([' ', '-'], "_");
        let all = Self::ALL.iter().copied();
        all.clone().find(|p| p.name() == name).or_else(|| {
            all.clone()
                .find(|p| p.title().to_lowercase().replace(' ', "_") == name)
        })
    }
    /// Shown over the rest of the window, which it may cover.
    pub fn window(self) -> bool {
        self >= Self::Effects
    }
    pub fn menu(self) -> bool {
        (Self::FileMenu..=Self::TimeSignature).contains(&self)
    }
    /// Shows one track, so it needs to know which.
    fn wants_track(self) -> bool {
        matches!(
            self,
            Self::PianoRoll | Self::Effects | Self::Instrument | Self::Plugins
        )
    }
}

/// One control, by the name it has on screen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Control {
    pub place: Place,
    pub name: String,
    /// Every track has one.
    pub each: bool,
}
/// Written by a test that opens every place and reads what is there. That test
/// fails when a control is renamed or removed and this list still has it.
pub static CONTROLS: LazyLock<Vec<Control>> = LazyLock::new(|| read(include_str!("controls.txt")));

/// Lines of a place, then its controls with a tab in front. A star marks those
/// that every track has.
pub fn read(text: &str) -> Vec<Control> {
    let mut place = None;
    let mut all = vec![];
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('\t') {
            let short = name.strip_suffix(" *");
            all.extend(place.map(|place| Control {
                place,
                name: short.unwrap_or(name).into(),
                each: short.is_some(),
            }));
        } else {
            place = Place::named(line);
        }
    }
    all
}
#[cfg(test)]
pub fn write(all: &[Control]) -> String {
    let mut text = String::new();
    let mut last = None;
    for c in all {
        if last != Some(c.place) {
            text.push_str(c.place.name());
            text.push('\n');
            last = Some(c.place);
        }
        let star = if c.each { " *" } else { "" };
        text.push_str(&format!("\t{}{star}\n", c.name));
    }
    text
}

/// How to show things and everything there is to show. Producer always has it,
/// since looking controls up one by one keeps people waiting.
pub fn showing() -> String {
    let mut text = include_str!("showing.md").trim_end().to_owned();
    text.push_str("\nCONTROLS by place:");
    for place in Place::ALL {
        let here = CONTROLS.iter().filter(|c| c.place == *place);
        let names: Vec<_> = here
            .map(|c| format!("{}{}", c.name, if c.each { "*" } else { "" }))
            .collect();
        text.push_str(&format!("\n{}: {}", place.name(), names.join(" | ")));
    }
    text.push('\n');
    text
}

/// How many words of a search a control misses, then how closely the rest fit.
fn score(c: &Control, query: &str) -> Option<(usize, usize)> {
    let name = c.name.to_lowercase();
    let home = format!("{} {}", c.place.title(), c.place.words()).to_lowercase();
    let (mut total, mut missed) = (0, 0);
    let (mut named, mut placed) = (false, false);
    for word in query.split_whitespace() {
        // "a" and "to" are inside many names and mean none of them.
        let part = word.chars().count() > 2;
        if name
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == word)
        {
            named = true;
        } else if part && name.contains(word) {
            named = true;
            total += 1;
        } else if part && home.contains(word) {
            placed = true;
            total += 3;
        } else {
            missed += 1;
        }
    }
    if !named && !placed && missed > 0 {
        return None;
    }
    // Without a word of the name, only the place matched.
    let place = if named { 0 } else { 10 };
    Some((missed, total + place + usize::from(name != query)))
}
/// The controls and places that answer a search, best first.
pub fn search(query: &str) -> Value {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = CONTROLS
        .iter()
        .filter_map(|c| Some((score(c, &query)?, c)))
        .collect();
    // Extra words are fine, but only the closest answers are worth reading.
    let least = found.iter().map(|((missed, _), _)| *missed).min();
    found.retain(|((missed, _), _)| Some(*missed) == least);
    found.sort_by_key(|(score, _)| *score);
    let controls: Vec<_> = found
        .iter()
        .take(24)
        .map(|(_, c)| {
            let mut row = json!({"control":c.name,"place":c.place.name()});
            if c.each {
                row["per_track"] = json!(true)
            }
            row
        })
        .collect();
    let places: Vec<_> = Place::ALL
        .iter()
        .filter(|p| {
            let text = format!("{} {} {}", p.name(), p.title(), p.words()).to_lowercase();
            !query.is_empty() && query.split_whitespace().all(|w| text.contains(w))
        })
        .map(|p| json!({"place":p.name(),"title":p.title()}))
        .collect();
    let mut result = json!({"controls":controls,"places":places});
    if controls.is_empty() && places.is_empty() {
        result["all_places"] = Place::ALL.iter().map(|p| p.name()).collect();
        result["note"] = json!("Nothing by that name. Try one everyday word.");
    }
    result
}

/// A track by number or by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Which {
    Index(usize),
    Name(String),
}
impl Which {
    fn find(&self, p: &Project) -> Result<usize> {
        match self {
            Self::Index(i) => {
                ensure!(*i < p.tracks.len(), "There is no track {i}");
                Ok(*i)
            }
            Self::Name(name) => {
                let same = |t: &Track| t.name.trim().eq_ignore_ascii_case(name.trim());
                p.tracks
                    .iter()
                    .position(same)
                    .with_context(|| format!("There is no track called {name}"))
            }
        }
    }
}
/// Something to point at. Plain text names a control.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Light {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Which>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<[u32; 2]>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LightForm {
    Control(String),
    Full(Light),
}
/// Where to go and what to point at there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Show {
    #[serde(alias = "panel", skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// The musician's message asked for it, as Producer understood it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Which>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<usize>,
    /// The first and last bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<[u32; 2]>,
    /// Select those bars too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub select: bool,
    /// Fill the view with the target.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub zoom: bool,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub lane: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub highlight: Vec<LightForm>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    /// The Next button.
    #[default]
    Next,
    /// Using the highlighted control.
    Use,
    /// Opening a place.
    Open(String),
    Play,
    /// Any change to the song.
    Change,
    /// Sending Producer a message.
    Message,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stop {
    pub text: String,
    pub show: Show,
    pub done: Done,
    /// What Show me does to the song, as normal edits.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Value>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tour {
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    pub steps: Vec<Stop>,
}

/// What a light is on. Songs change while Producer works, so these are
/// identities, never positions.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    /// A control, whose track it belongs to, and where to look for it.
    Control(String, Option<u64>, Option<Place>),
    Place(Place),
    Track(u64),
    Clip(u64),
    Note(u64, u8, u32),
    Bars(f32, f32),
}
/// Somewhere to go, checked against the song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Move {
    pub place: Option<Place>,
    pub track: Option<u64>,
    pub clip: Option<u64>,
    /// Notes of that clip, by pitch and start.
    pub notes: Vec<(u8, u32)>,
    pub bars: Option<(f32, f32)>,
    pub select: bool,
    /// Only point at the track and clip. What someone has selected stays.
    pub look: bool,
    pub zoom: bool,
    /// Someone is waiting to see it, so nothing asks them again.
    pub asked: bool,
    /// The lane, and whether it is the master's.
    pub lane: Option<(AutomationTarget, bool)>,
    pub lights: Vec<(On, String)>,
    /// "Vocal in the mixer".
    pub title: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub text: String,
    pub go: Move,
    pub done: Done,
    pub edits: Vec<Value>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub name: String,
    pub asked: bool,
    pub steps: Vec<Step>,
    /// The tracks its edits were written for.
    pub tracks: Vec<u64>,
    /// As it was asked for, to save.
    pub plan: Tour,
}
/// What Producer hands the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    Show(Move),
    Tour(Box<Route>),
}
impl Guide {
    pub fn title(&self) -> &str {
        match self {
            Self::Show(go) => &go.title,
            Self::Tour(route) => &route.name,
        }
    }
    /// The musician asked for this and is waiting to see it.
    pub fn asked(&self) -> bool {
        match self {
            Self::Show(go) => go.asked,
            Self::Tour(route) => route.asked,
        }
    }
}

fn place(name: &str) -> Result<Place> {
    Place::named(name).with_context(|| {
        let all: Vec<_> = Place::ALL.iter().map(|p| p.name()).collect();
        format!(
            "There is no place called {name}. Places: {}",
            all.join(", ")
        )
    })
}
fn clip_of(p: &Project, track: usize, clip: usize) -> Result<&Clip> {
    let t = &p.tracks[track];
    let c = t.clips.get(clip);
    c.with_context(|| format!("{} has no clip {clip}", t.name))
}
fn bars_of(p: &Project, [a, b]: [u32; 2]) -> Result<(f32, f32)> {
    ensure!(a >= 1 && b >= a, "Bars count from 1, first then last");
    let (from, to) = (p.meter.bar_start(a), p.meter.bar_end(b));
    ensure!(to <= MAX_BEATS, "Bar {b} is past the longest song");
    Ok((from, to))
}
fn keys(c: &Clip, notes: &[usize]) -> Result<Vec<(u8, u32)>> {
    notes
        .iter()
        .map(|&n| {
            let note = c.notes.get(n);
            let note = note.with_context(|| format!("{} has no note {n}", c.name))?;
            Ok((note.pitch, note.start.to_bits()))
        })
        .collect()
}
/// Finds a control in the list, with the track written after " · " if any.
fn control(name: &str, place: Option<Place>) -> Result<(&'static Control, Option<&str>)> {
    let (short, owner) = match name.split_once(" · ") {
        Some((name, owner)) => (name.trim(), Some(owner.trim())),
        None => (name.trim(), None),
    };
    // The list marks what every track has with a star, and menus end in dots.
    let bare = |name: &str| {
        let name = name.trim_end_matches(['*', '.', '…', ' ']);
        name.to_lowercase()
    };
    let named = || {
        let same = |c: &&Control| bare(&c.name) == bare(short);
        CONTROLS.iter().filter(same)
    };
    let found = named().find(|c| Some(c.place) == place).or(named().next());
    let found = found.with_context(|| {
        let near = search(short);
        let near: Vec<_> = near["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .take(5)
            .filter_map(|c| c["control"].as_str())
            .collect();
        let near = if near.is_empty() {
            String::new()
        } else {
            format!(" Close: {}.", near.join(", "))
        };
        format!("There is no control called {short}.{near} Search with inspect controls.")
    })?;
    Ok((found, owner))
}
impl LightForm {
    fn full(&self) -> Light {
        match self {
            Self::Control(name) => Light {
                control: Some(name.clone()),
                ..Default::default()
            },
            Self::Full(light) => light.clone(),
        }
    }
}
impl Show {
    /// Turns numbers into identities, or says what does not exist.
    pub fn resolve(&self, p: &Project) -> Result<Move> {
        let mut go = Move {
            zoom: self.zoom,
            select: self.select,
            asked: self.asked,
            ..Default::default()
        };
        go.place = self.place.as_deref().map(place).transpose()?;
        let track = self.track.as_ref().map(|t| t.find(p)).transpose()?;
        let mut what = vec![];
        if let Some(i) = track {
            go.track = Some(p.tracks[i].id.0);
            what.push(p.tracks[i].name.clone());
        }
        if let Some(j) = self.clip {
            let i = track.context("Give the clip's track")?;
            let c = clip_of(p, i, j)?;
            go.clip = Some(c.id.0);
            if !c.name.is_empty() {
                what.push(c.name.clone());
            }
            go.notes = keys(c, &self.notes)?;
            if go.place.is_none() && !self.notes.is_empty() {
                go.place = Some(Place::PianoRoll);
            }
        } else {
            ensure!(self.notes.is_empty(), "Give the notes' track and clip");
        }
        if let Some(bars) = self.bars {
            go.bars = Some(bars_of(p, bars)?);
            let [a, b] = bars;
            what.push(if a == b {
                format!("Bar {a}")
            } else {
                format!("Bars {a}–{b}")
            });
        }
        if !self.lane.is_null() {
            let lane: ops::Lane = serde_json::from_value(self.lane.clone())?;
            let (_, target, _) = lane.find(p, track)?;
            go.lane = Some((target, track.is_none()));
            go.place = Some(Place::Automation);
        }
        for form in &self.highlight {
            let light = form.full();
            let own = light.track.as_ref().or(self.track.as_ref());
            let own = own.map(|t| t.find(p)).transpose()?;
            let label = super::board::short(&light.label, 80);
            let inside = light.place.as_deref().map(place).transpose()?;
            if let Some(name) = &light.control {
                let (c, owner) = control(name, inside.or(go.place))?;
                let owner = match owner {
                    Some(o) if o.eq_ignore_ascii_case("master") => None,
                    Some(o) => Some(Which::Name(o.into()).find(p)?),
                    None => own,
                };
                let owner = owner.filter(|_| c.each).map(|i| p.tracks[i].id.0);
                // A place written out wins over the first one in the list.
                let home = inside.or(go.place).unwrap_or(c.place);
                let known = CONTROLS.iter().any(|k| k.place == home && k.name == c.name);
                go.place = go.place.or(Some(home));
                go.track = go.track.or(owner);
                let home = if known { home } else { c.place };
                go.lights
                    .push((On::Control(c.name.clone(), owner, Some(home)), label));
                if what.is_empty() || what.len() == 1 && self.track.is_some() {
                    what.push(c.name.clone());
                }
            } else if let Some(bars) = light.bars {
                let (a, b) = bars_of(p, bars)?;
                go.bars = go.bars.or(Some((a, b)));
                go.lights.push((On::Bars(a, b), label));
            } else if let Some(j) = light.clip.or(self.clip.filter(|_| !light.notes.is_empty())) {
                let i = own.context("Give the clip's track")?;
                let c = clip_of(p, i, j)?;
                if light.notes.is_empty() {
                    go.lights.push((On::Clip(c.id.0), label));
                    go.track = go.track.or(Some(p.tracks[i].id.0));
                    go.clip = go.clip.or(Some(c.id.0));
                    continue;
                }
                go.place = go.place.or(Some(Place::PianoRoll));
                go.track = Some(p.tracks[i].id.0);
                go.clip = Some(c.id.0);
                for (n, (pitch, start)) in keys(c, &light.notes)?.into_iter().enumerate() {
                    if !go.notes.contains(&(pitch, start)) {
                        go.notes.push((pitch, start));
                    }
                    let label = if n == 0 { label.clone() } else { String::new() };
                    go.lights.push((On::Note(c.id.0, pitch, start), label));
                }
            } else if let Some(t) = &light.track {
                let id = p.tracks[t.find(p)?].id.0;
                go.track = go.track.or(Some(id));
                go.lights.push((On::Track(id), label));
            } else {
                let place =
                    inside.context("Highlight a control, place, track, clip, notes or bars")?;
                go.place = go.place.or(Some(place));
                go.lights.push((On::Place(place), label));
            }
        }
        if go.place.is_none() && (go.track.is_some() || go.bars.is_some()) {
            go.place = Some(Place::Arrangement);
        }
        let Some(place) = go.place else {
            bail!("Say where to go or what to highlight")
        };
        ensure!(
            !place.wants_track() || !p.tracks.is_empty(),
            "The song has no track to open {} for",
            place.said()
        );
        go.look = track.is_none()
            && go.notes.is_empty()
            && !matches!(place, Place::Effects | Place::Instrument | Place::Plugins);
        // Without a light, the target itself is worth pointing at.
        if go.lights.is_empty() {
            let clip = go.clip.zip(go.track).map(|(c, _)| c);
            if !go.notes.is_empty() {
                let clip = go.clip.unwrap_or_default();
                go.lights = go
                    .notes
                    .iter()
                    .map(|&(pitch, start)| (On::Note(clip, pitch, start), String::new()))
                    .collect();
            } else if place == Place::Arrangement && clip.is_some() {
                go.lights = clip
                    .map(|c| (On::Clip(c), String::new()))
                    .into_iter()
                    .collect();
            } else if place == Place::Arrangement && go.bars.is_some() {
                let (a, b) = go.bars.unwrap_or_default();
                go.lights = vec![(On::Bars(a, b), String::new())];
            } else if matches!(place, Place::Arrangement | Place::Mixer) && go.track.is_some() {
                let id = go.track.unwrap_or_default();
                go.lights = vec![(On::Track(id), String::new())];
            } else if place < Place::FileMenu {
                go.lights = vec![(On::Place(place), String::new())];
            }
        }
        go.lights.truncate(64);
        go.title = if what.is_empty() {
            place.said().to_owned()
        } else {
            format!("{} in {}", what.join(" · "), place.said())
        };
        Ok(go)
    }
    /// Several moves in one reply are one move to the last place.
    pub fn then(mut self, next: Self) -> Self {
        let moved = next.place.is_some() || next.track.is_some() || next.bars.is_some();
        if moved {
            self.highlight.clear();
        }
        if next.track.is_some() {
            self.track = next.track;
            self.clip = None;
            self.notes.clear();
            self.lane = Value::Null;
        }
        self.place = next.place.or(self.place);
        self.clip = next.clip.or(self.clip);
        self.bars = next.bars.or(self.bars);
        self.asked |= next.asked;
        self.zoom |= next.zoom;
        self.select |= next.select;
        if !next.notes.is_empty() {
            self.notes = next.notes;
        }
        if !next.lane.is_null() {
            self.lane = next.lane;
        }
        self.highlight.extend(next.highlight);
        self
    }
}
/// Tours stay short enough to finish.
const MOST_STEPS: usize = 24;
impl Tour {
    pub fn resolve(&self, p: &Project) -> Result<Route> {
        ensure!(!self.steps.is_empty(), "A tour needs steps");
        ensure!(
            self.steps.len() <= MOST_STEPS,
            "Use at most {MOST_STEPS} steps"
        );
        let name = super::board::short(&self.name, 60);
        let steps = self.steps.iter().enumerate();
        let steps = steps
            .map(|(i, s)| s.resolve(p).with_context(|| format!("Step {}", i + 1)))
            .collect::<Result<_>>()?;
        Ok(Route {
            name: if name.is_empty() { "Tour".into() } else { name },
            asked: self.asked,
            steps,
            tracks: p.tracks.iter().map(|t| t.id.0).collect(),
            plan: self.kept(p),
        })
    }
    /// For another day and maybe another song: tracks by name, and no edits,
    /// which only fit the song they were written for.
    fn kept(&self, p: &Project) -> Self {
        let named = |t: &mut Option<Which>| {
            if let Some(Which::Index(i)) = t
                && let Some(track) = p.tracks.get(*i)
            {
                *t = Some(Which::Name(track.name.clone()));
            }
        };
        let mut tour = self.clone();
        tour.asked = false;
        for s in &mut tour.steps {
            s.edits.clear();
            named(&mut s.show.track);
            for light in &mut s.show.highlight {
                if let LightForm::Full(light) = light {
                    named(&mut light.track);
                }
            }
        }
        tour
    }
    /// In a song without the track, clip or bar a step was about, it still
    /// shows the place.
    pub fn adapt(&self, p: &Project) -> Result<Route> {
        let mut tour = self.clone();
        for s in &mut tour.steps {
            if s.resolve(p).is_ok() {
                continue;
            }
            let show = std::mem::take(&mut s.show);
            let place = show.place.clone();
            let kept = show.highlight.into_iter().filter_map(|l| {
                let light = l.full();
                let name = light.control?;
                let name = name.split(" · ").next().unwrap_or_default().to_owned();
                Some(LightForm::Full(Light {
                    control: Some(name),
                    place: light.place,
                    label: light.label,
                    ..Default::default()
                }))
            });
            s.show = Show {
                place,
                highlight: kept.collect(),
                ..Default::default()
            };
            if s.resolve(p).is_err() {
                s.show = Show {
                    place: Some(Place::Arrangement.name().into()),
                    ..Default::default()
                };
            }
        }
        tour.resolve(p)
    }
}
impl Stop {
    fn resolve(&self, p: &Project) -> Result<Step> {
        let text = super::board::short(&self.text, 400);
        ensure!(!text.is_empty(), "Say what this step is about");
        let go = self.show.resolve(p)?;
        if let Done::Open(name) = &self.done {
            place(name)?;
        }
        ensure!(
            self.done != Done::Use
                || go
                    .lights
                    .iter()
                    .any(|(on, _)| !matches!(on, On::Place(_) | On::Bars(..))),
            "Highlight the control to use"
        );
        if !self.edits.is_empty() {
            practice(&self.edits, p)?;
        }
        Ok(Step {
            text,
            go,
            done: self.done.clone(),
            edits: self.edits.clone(),
        })
    }
}
/// The song after a step's edits. These run while the window waits, so they
/// use nothing that has to be fetched.
pub fn practice(edits: &[Value], p: &Project) -> Result<Project> {
    ensure!(edits.len() <= 32, "Show at most 32 edits in a step");
    ensure!(
        edits
            .iter()
            .all(|e| e.get("source").is_none() && e["op"] != "sample"),
        "A step's edits can’t bring in recordings"
    );
    let raw = json!({"message":"","edits":edits}).to_string();
    let cancel = || false;
    let quiet = |_: &'static str| {};
    let mut sampler = sampling::Sampler::new(&cancel, &quiet);
    let done = Proposal::parse_scoped(&raw, p, false, &Scope::default(), &mut sampler)?;
    Ok(done.project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(v: Value) -> Result<Move> {
        serde_json::from_value::<Show>(v)
            .unwrap()
            .resolve(&Project::demo())
    }

    #[test]
    fn places_have_one_name_each_and_answer_to_their_title() {
        let mut names: Vec<_> = Place::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        let all = names.len();
        names.dedup();
        assert_eq!(names.len(), all);
        for &p in Place::ALL {
            assert_eq!(Place::named(p.name()), Some(p));
        }
        assert_eq!(Place::named("Piano roll"), Some(Place::PianoRoll));
        assert_eq!(Place::named("settings-providers"), Some(Place::Providers));
        assert!(Place::Credits.window() && !Place::Mixer.window());
        assert!(Place::SongKey.menu() && !Place::Effects.menu());
    }
    #[test]
    fn a_move_names_what_it_shows_and_says_what_is_missing() {
        let p = Project::demo();
        let name = &p.tracks[1].name;
        let go = show(json!({"place":"mixer","track":1})).unwrap();
        assert_eq!(go.title, format!("{name} in the mixer"));
        assert!(matches!(go.lights[..], [(On::Track(_), _)]));
        let go = show(json!({"bars":[3,4]})).unwrap();
        assert_eq!(go.title, "Bars 3–4 in the arrangement");
        assert_eq!(go.bars, Some((8., 16.)));
        let go = show(json!({"track":name.to_uppercase(),"clip":0,"notes":[0]})).unwrap();
        assert_eq!(go.place, Some(Place::PianoRoll));
        assert_eq!(go.notes.len(), 1);
        let go = show(json!({"highlight":["Metronome"]})).unwrap();
        assert_eq!(go.place, Some(Place::TopBar));
        let why = |v| format!("{:#}", show(v).unwrap_err());
        assert!(why(json!({"place":"garage"})).contains("piano_roll"));
        assert!(why(json!({"track":99})).contains("no track 99"));
        assert!(why(json!({"highlight":["Metronom"]})).contains("Close: Metronome"));
        assert!(why(json!({"clip":0})).contains("track"));
        assert!(show(json!({})).is_err());
    }
    #[test]
    fn producer_knows_every_control_before_it_is_asked() {
        let all = showing();
        assert!(INSTRUCTIONS.contains(&all));
        let mut listed = 0;
        for line in all.split("CONTROLS by place:\n").nth(1).unwrap().lines() {
            let (place, names) = line.split_once(": ").unwrap();
            let place = Place::named(place).unwrap();
            // Every name works as it is written there.
            for name in names.split(" | ").filter(|n| !n.is_empty()) {
                let (c, _) = control(name, Some(place)).unwrap();
                assert_eq!((c.place, c.each), (place, name.ends_with('*')), "{name}");
                listed += 1;
            }
        }
        assert_eq!(listed, CONTROLS.len());
        assert!(control("Audio mix", None).is_ok());
        let found = search("export as a wav please");
        assert_eq!(found["controls"][0]["place"], "export");
    }
    #[test]
    fn producer_says_when_the_musician_asked_to_be_shown() {
        let p = Project::demo();
        let guide = |v: Value| {
            Guide::Show(
                serde_json::from_value::<Show>(v)
                    .unwrap()
                    .resolve(&p)
                    .unwrap(),
            )
        };
        assert!(guide(json!({"place":"mixer","asked":true})).asked());
        assert!(!guide(json!({"place":"mixer"})).asked());
        let plan = json!({"asked":true,"steps":[{"text":"Look","show":{"place":"mixer"}}]});
        let tour: Tour = serde_json::from_value(plan).unwrap();
        let route = tour.resolve(&p).unwrap();
        // It was about that message, not about running the tour again.
        assert!(!route.plan.asked);
        assert!(Guide::Tour(Box::new(route)).asked());
    }
    #[test]
    fn several_moves_become_one() {
        let one = |v| serde_json::from_value::<Show>(v).unwrap();
        let all = one(json!({"place":"mixer","track":0,"highlight":["Pan"]}))
            .then(one(json!({"track":1})))
            .then(one(json!({"highlight":["Mute"]})));
        assert_eq!(
            all,
            one(json!({"place":"mixer","track":1,"highlight":["Mute"]}))
        );
    }
    #[test]
    fn a_saved_tour_finds_its_tracks_again_or_does_without() {
        let p = Project::demo();
        let tour: Tour = serde_json::from_value(json!({"name":"Pan","steps":[
            {"text":"Turn this","done":"use","show":{"place":"mixer","track":1,"highlight":["Pan"]}},
            {"text":"Then listen","done":"play","show":{"place":"top_bar"}},
            {"text":"Open it","done":{"open":"piano_roll"},"show":{"track":1,"clip":0}}
        ]}))
        .unwrap();
        let route = tour.resolve(&p).unwrap();
        let name = p.tracks[1].name.clone();
        assert_eq!(route.plan.steps[0].show.track, Some(Which::Name(name)));
        let mut other = p.clone();
        other.tracks.swap(0, 1);
        let again = route.plan.adapt(&other).unwrap();
        assert_eq!(again.steps[0].go.track, route.steps[0].go.track);
        let empty = route.plan.adapt(&Project::default()).unwrap();
        assert_eq!(empty.steps[0].go.place, Some(Place::Mixer));
        assert!(Tour::default().resolve(&p).is_err());
    }

    #[test]
    fn everything_the_instructions_show_works_in_the_demo() {
        use crate::producer::actions::Action;
        let p = Project::demo();
        let text = include_str!("showing.md");
        let mut shown = 0;
        for line in text.lines().filter(|l| l.starts_with("{\"action\"")) {
            match serde_json::from_str(line).unwrap() {
                Action::Show(show) => {
                    show.resolve(&p).unwrap();
                }
                Action::Tour(tour) => {
                    let route = tour.resolve(&p).unwrap();
                    for s in route.steps.iter().filter(|s| !s.edits.is_empty()) {
                        assert!(practice(&s.edits, &p).unwrap() != p);
                    }
                }
                other => panic!("{other:?}"),
            }
            shown += 1;
        }
        assert_eq!(shown, 7);
        assert!(text.contains(&format!("at most {MOST_STEPS}")));
    }
}
