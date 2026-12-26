//! What the model may write. The EDIT section of `cue.md` lists the same operations for it.
use super::*;

/// An explicit list of `[track, clip]`, or every clip that matches.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub(in crate::producer) enum Pick {
    List(Vec<ClipId>),
    Where(Filter),
}
#[derive(Deserialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub(in crate::producer) struct Filter {
    pub tracks: Option<Vec<usize>>,
    pub from: f32,
    pub to: Option<f32>,
    pub name: Option<String>,
}
/// Recordings with their root notes, or one of a library instrument for all of it.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub(in crate::producer) enum Recordings {
    Each(Vec<(String, u8)>),
    Whole(String),
}
impl Default for Recordings {
    fn default() -> Self {
        Self::Each(vec![])
    }
}
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Any,
    Midi,
    Audio,
}

/// An automation lane by name, EQ band, or plug-in parameter.
#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub(in crate::producer) enum Lane {
    Fixed(AutomationTarget),
    Param { insert: usize, param: String },
}
impl Lane {
    /// The lane's place in the song and what its track is called. Without a
    /// track it is the master's volume.
    pub fn find(
        &self,
        p: &Project,
        track: Option<usize>,
    ) -> Result<(usize, AutomationTarget, String)> {
        let Some(i) = track else {
            return Ok((MASTER, self.resolve(&p.master_track())?, "Master".into()));
        };
        let t = p.tracks.get(i).context("Missing track")?;
        Ok((i, self.resolve(t)?, t.name.clone()))
    }
    pub fn resolve(&self, t: &Track) -> Result<AutomationTarget> {
        Ok(match self {
            Self::Fixed(target) => *target,
            Self::Param { insert, param } => {
                let slot = t.inserts.get(*insert).context("Missing plug-in")?;
                AutomationTarget::Plugin(slot.id.into(), knob(slot, param)?)
            }
        })
    }
}
/// Parameters go by name, since their numbers are opaque and easy to misread.
pub(super) fn knob(slot: &plugins::Slot, name: &str) -> Result<u32> {
    let entry = plugins::lookup(&slot.uid);
    let known = entry.as_ref().map_or(&[][..], |e| &e.controls);
    known
        .iter()
        .find(|k| k.name.eq_ignore_ascii_case(name.trim()))
        .or_else(|| {
            let id: u32 = name.parse().ok()?;
            known.iter().find(|k| k.id == id)
        })
        .map(|k| k.id)
        .with_context(|| format!("{} has no parameter named {name}", slot.name))
}

/// Distinguishes `"field": null` from an absent field.
fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.
}
fn quiet() -> f32 {
    -45.
}
fn pause() -> f32 {
    0.3
}
fn sixteenth() -> f32 {
    0.25
}
fn single() -> u32 {
    1
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::producer) enum Repair {
    Denoise,
    Declick,
    Declip,
    Dehum,
    Deess,
    Debreath,
    RemoveDc,
}
impl Repair {
    pub fn label(self) -> &'static str {
        match self {
            Self::Denoise => "Reduced noise",
            Self::Declick => "Removed clicks",
            Self::Declip => "Rebuilt clipped peaks",
            Self::Dehum => "Removed hum",
            Self::Deess => "Softened sibilance",
            Self::Debreath => "Lowered breaths",
            Self::RemoveDc => "Removed DC offset",
        }
    }
}
#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::producer) enum Edge {
    Start,
    End,
}
#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::producer) enum LengthStyle {
    Legato,
    Staccato,
}
#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::producer) enum Direction {
    Up,
    Down,
    UpDown,
}
#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::producer) enum LyricFile {
    Lrc,
    Srt,
}

/// `[beat, value]`, or `[beat, value, true]` to glide to the next point.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub(in crate::producer) enum Bend {
    Step(f32, f32),
    Glide(f32, f32, bool),
}
impl Bend {
    pub fn point(self, control: Control) -> ControlPoint {
        let (beat, value, glide) = match self {
            Self::Step(beat, value) => (beat, value, false),
            Self::Glide(beat, value, glide) => (beat, value, glide),
        };
        ControlPoint {
            control,
            beat,
            value,
            glide,
        }
    }
}
/// `[beat, value]`, or `[beat, value, "smooth"]` to shape the way out.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub(in crate::producer) enum Knot {
    Line(f32, f32),
    Shaped(f32, f32, Curve),
}
impl From<Knot> for AutomationPoint {
    fn from(k: Knot) -> Self {
        let (beat, value, curve) = match k {
            Knot::Line(beat, value) => (beat, value, Curve::Linear),
            Knot::Shaped(beat, value, curve) => (beat, value, curve),
        };
        Self { beat, value, curve }
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(in crate::producer) struct ClipSet {
    pub clips: Pick,
    pub name: Option<String>,
    pub mute: Option<bool>,
    #[serde(default, deserialize_with = "some")]
    pub color: Option<Option<[u8; 3]>>,
    pub gain_db: Option<f32>,
    pub offset: Option<f32>,
    pub reverse: Option<bool>,
    pub repeat: Option<bool>,
    #[serde(default, deserialize_with = "some")]
    pub loop_region: Option<Option<LoopRegion>>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub semitones: Option<f32>,
    pub stretch: Option<f32>,
    pub pitch: Option<f32>,
    #[serde(default, deserialize_with = "some")]
    pub formant: Option<Option<f32>>,
    #[serde(default, deserialize_with = "some")]
    pub source_bpm: Option<Option<f32>>,
    pub mode: Option<StretchMode>,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::producer) enum Op {
    // Song
    Song {
        name: Option<String>,
        key: Option<String>,
        swing: Option<f32>,
        master_db: Option<f32>,
        #[serde(rename = "loop")]
        bounds: Option<(f32, f32)>,
        repeat: Option<bool>,
    },
    TempoChange {
        start: f32,
        bpm: Option<f32>,
        #[serde(default)]
        ramp: bool,
        #[serde(default = "yes")]
        follow: bool,
    },
    KeyChange {
        start: f32,
        key: Option<String>,
    },

    // Tracks and mixer
    TrackSet {
        tracks: Vec<usize>,
        name: Option<String>,
        sound: Option<Sound>,
        /// A preset's name, or the fields to change. Null is the plain voice.
        #[serde(default, deserialize_with = "some")]
        tone: Option<Option<Value>>,
        mute: Option<bool>,
        solo: Option<bool>,
        disabled: Option<bool>,
        folder: Option<String>,
        #[serde(default, deserialize_with = "some")]
        color: Option<Option<[u8; 3]>>,
        #[serde(default, deserialize_with = "some")]
        swing: Option<Option<f32>>,
    },
    TrackDelete {
        tracks: Vec<usize>,
    },
    TrackDuplicate {
        tracks: Vec<usize>,
        #[serde(default = "yes")]
        clips: bool,
    },
    TrackOrder {
        tracks: Vec<usize>,
    },
    Route {
        track: usize,
        #[serde(default, deserialize_with = "some")]
        output: Option<Option<usize>>,
        #[serde(default, deserialize_with = "some")]
        send_a: Option<Option<usize>>,
        send_a_level: Option<f32>,
        #[serde(default, deserialize_with = "some")]
        send_b: Option<Option<usize>>,
        send_b_level: Option<f32>,
        /// Every send as [bus, level] pairs, replacing the current ones.
        sends: Option<Vec<(Option<usize>, f32)>>,
        #[serde(default, deserialize_with = "some")]
        duck: Option<Option<usize>>,
        duck_amount: Option<f32>,
        duck_release: Option<f32>,
    },
    /// No track means the master.
    Fx {
        track: Option<usize>,
        set: Value,
    },
    PluginAdd {
        track: usize,
        name: String,
        at: Option<usize>,
    },
    PluginSet {
        track: usize,
        insert: usize,
        bypass: Option<bool>,
        to: Option<usize>,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
    PluginRemove {
        track: usize,
        insert: usize,
    },
    Freeze {
        tracks: Vec<usize>,
        #[serde(default = "yes")]
        on: bool,
    },
    Bounce {
        tracks: Vec<usize>,
        name: String,
        from: Option<f32>,
        to: Option<f32>,
        #[serde(default)]
        mute_sources: bool,
    },
    LaneSet {
        track: Option<usize>,
        target: Lane,
        bypass: Option<bool>,
        #[serde(default)]
        delete: bool,
        thin: Option<f32>,
    },
    LaneMove {
        track: Option<usize>,
        target: Lane,
        to_track: Option<usize>,
        from: f32,
        to: f32,
        at: f32,
        #[serde(default = "one")]
        time_scale: f32,
        #[serde(default = "one")]
        value_scale: f32,
        #[serde(default)]
        offset: f32,
        #[serde(default)]
        copy: bool,
    },

    // Arrangement
    SectionCopy {
        #[serde(default)]
        tracks: Vec<usize>,
        from: f32,
        to: f32,
        at: f32,
        #[serde(default)]
        insert: bool,
        #[serde(default)]
        cut: bool,
    },
    SectionDelete {
        #[serde(default)]
        tracks: Vec<usize>,
        from: f32,
        to: f32,
        #[serde(default = "yes")]
        close: bool,
    },
    Bars {
        bar: u32,
        count: i32,
    },
    ClipSet(Box<ClipSet>),
    ClipMove {
        clips: Pick,
        track: Option<usize>,
        start: Option<f32>,
        by: Option<f32>,
        #[serde(default)]
        copy: bool,
    },
    ClipDelete {
        clips: Pick,
    },
    ClipTrim {
        clips: Pick,
        from: f32,
        to: f32,
    },
    ClipResize {
        clips: Pick,
        edge: Edge,
        by: f32,
    },
    ClipSplit {
        clips: Pick,
        at: Vec<f32>,
    },
    ClipJoin {
        clips: Pick,
    },
    ClipLink {
        clips: Pick,
        #[serde(default = "yes")]
        on: bool,
    },
    ClipGroup {
        clips: Pick,
        #[serde(default = "yes")]
        on: bool,
    },

    // Audio
    Fit {
        clips: Pick,
        beats: Option<f32>,
        bars: Option<u32>,
    },
    Warp {
        track: usize,
        clip: usize,
        markers: Option<Vec<(f32, f32)>>,
        beats_at: Option<Vec<f32>>,
    },
    QuantizeAudio {
        clips: Pick,
        guide: Option<ClipId>,
        grid: f32,
        #[serde(default = "one")]
        strength: f32,
        #[serde(default)]
        swing: f32,
    },
    Align {
        clips: Pick,
        guide: ClipId,
    },
    Crossfade {
        left: ClipId,
        right: ClipId,
        seconds: f32,
    },
    Normalize {
        clips: Pick,
        db: f32,
        #[serde(default)]
        lufs: bool,
    },
    StripSilence {
        clips: Pick,
        #[serde(default = "quiet")]
        db: f32,
        #[serde(default = "pause")]
        min: f32,
    },
    Repair {
        clips: Pick,
        kind: Repair,
        amount: Option<f32>,
        noise: Option<(f32, f32)>,
        hz: Option<f32>,
    },
    Tune {
        clips: Pick,
        key: Option<String>,
        guide: Option<ClipId>,
        #[serde(default = "one")]
        strength: f32,
        glide_ms: Option<f32>,
        #[serde(default = "one")]
        vibrato: f32,
        #[serde(default)]
        formant: f32,
    },
    Stems {
        track: usize,
        clip: usize,
    },
    /// Puts a whole recording on the timeline, on a new track unless one is named.
    Place {
        source: String,
        name: String,
        start: f32,
        track: Option<usize>,
        gain_db: Option<f32>,
    },
    ReplaceAudio {
        clips: Pick,
        source: String,
    },
    Takes {
        clips: Pick,
    },
    Take {
        track: usize,
        clip: usize,
        take: usize,
        from: Option<f32>,
        to: Option<f32>,
        rating: Option<u8>,
        #[serde(default)]
        delete: bool,
    },

    // MIDI
    Quantize {
        clips: Pick,
        grid: f32,
        #[serde(default = "one")]
        strength: f32,
        #[serde(default)]
        ends: bool,
        #[serde(default)]
        swing: f32,
    },
    Humanize {
        clips: Pick,
        #[serde(default)]
        beats: f32,
        #[serde(default)]
        velocity: f32,
        #[serde(default)]
        seed: u32,
    },
    Transpose {
        clips: Pick,
        semitones: Option<i16>,
        degrees: Option<i16>,
    },
    Velocity {
        clips: Pick,
        scale: Option<f32>,
        add: Option<f32>,
        ramp: Option<(f32, f32)>,
        compress: Option<(f32, f32)>,
    },
    NoteLength {
        clips: Pick,
        scale: Option<f32>,
        beats: Option<f32>,
        style: Option<LengthStyle>,
    },
    ReverseNotes {
        clips: Pick,
    },
    Invert {
        clips: Pick,
    },
    SnapToKey {
        clips: Pick,
        key: Option<String>,
    },
    Strum {
        clips: Pick,
        spacing: f32,
    },
    Arpeggiate {
        clips: Pick,
        direction: Direction,
        rate: f32,
    },
    GrooveExtract {
        track: usize,
        clip: usize,
        name: String,
        grid: f32,
    },
    GrooveApply {
        clips: Pick,
        name: String,
        #[serde(default = "one")]
        strength: f32,
    },
    Controls {
        clips: Pick,
        control: Control,
        from: f32,
        to: f32,
        points: Vec<Bend>,
    },
    Expression {
        track: usize,
        clip: usize,
        notes: Vec<usize>,
        set: Value,
    },
    Keyswitches {
        track: usize,
        keys: Vec<Keyswitch>,
    },
    ReplacePitch {
        from: u8,
        to: u8,
    },

    // Samplers
    Sampler {
        track: usize,
        #[serde(default)]
        name: String,
        #[serde(default)]
        samples: Recordings,
        #[serde(default)]
        set: Value,
    },
    Zone {
        track: usize,
        zone: usize,
        set: Value,
    },
    Slice {
        track: usize,
        clip: usize,
        grid: Option<f32>,
        seconds: Option<Vec<f32>>,
    },

    // Lyrics and markers
    CueSet {
        cue: usize,
        start: Option<f32>,
        text: Option<String>,
        lyric: Option<bool>,
        singer: Option<String>,
        length: Option<f32>,
        words: Option<Vec<Word>>,
    },
    CueDelete {
        cues: Vec<usize>,
    },
    LyricTime {
        cue: usize,
        #[serde(default)]
        syllables: bool,
        length: Option<f32>,
        #[serde(default = "sixteenth")]
        grid: f32,
        beats: Option<Vec<f32>>,
        melody: Option<ClipId>,
        vocal: Option<ClipId>,
    },
    LyricShift {
        cues: Vec<usize>,
        #[serde(default)]
        by: f32,
        #[serde(default = "one")]
        scale: f32,
        grid: Option<f32>,
    },
    LyricPaste {
        text: String,
        bar: u32,
        #[serde(default = "single")]
        bars: u32,
    },
    LyricImport {
        format: LyricFile,
        text: String,
    },
    ReplaceText {
        from: String,
        to: String,
    },

    // Versions
    Restore {
        version: String,
        #[serde(default)]
        parts: Vec<String>,
    },
    Merge {
        version: String,
    },
    Revert {
        version: String,
        parts: Option<Vec<String>>,
    },
}

impl Op {
    /// What the thread shows while this operation is still streaming in.
    pub fn stage(&self) -> &'static str {
        use Op::*;
        match self {
            Song { .. } | TempoChange { .. } | KeyChange { .. } => "Drafting song settings",
            TrackSet { .. } | TrackDelete { .. } | TrackDuplicate { .. } | TrackOrder { .. } => {
                "Organizing tracks"
            }
            Route { .. } => "Drafting routing",
            Fx { .. } => "Drafting channel effects",
            PluginAdd { .. } | PluginSet { .. } | PluginRemove { .. } => "Drafting plug-ins",
            Freeze { .. } | Bounce { .. } => "Rendering tracks",
            LaneSet { .. } | LaneMove { .. } => "Drafting automation",
            SectionCopy { .. } | SectionDelete { .. } | Bars { .. } => "Rearranging sections",
            ClipSet(_)
            | ClipMove { .. }
            | ClipDelete { .. }
            | ClipTrim { .. }
            | ClipResize { .. }
            | ClipSplit { .. }
            | ClipJoin { .. }
            | ClipLink { .. }
            | ClipGroup { .. } => "Arranging clips",
            Fit { .. } | Warp { .. } | QuantizeAudio { .. } | Align { .. } => {
                "Fitting audio in time"
            }
            Crossfade { .. }
            | Normalize { .. }
            | StripSilence { .. }
            | Place { .. }
            | ReplaceAudio { .. }
            | Takes { .. }
            | Take { .. } => "Editing audio",
            Repair { .. } => "Repairing audio",
            Tune { .. } => "Tuning a performance",
            Stems { .. } => "Separating stems",
            Quantize { .. }
            | Humanize { .. }
            | Transpose { .. }
            | Velocity { .. }
            | NoteLength { .. }
            | ReverseNotes { .. }
            | Invert { .. }
            | SnapToKey { .. }
            | Strum { .. }
            | Arpeggiate { .. }
            | GrooveExtract { .. }
            | GrooveApply { .. }
            | Controls { .. }
            | Expression { .. }
            | Keyswitches { .. }
            | ReplacePitch { .. } => "Shaping MIDI",
            Sampler { .. } | Zone { .. } | Slice { .. } => "Building an instrument",
            CueSet { .. }
            | CueDelete { .. }
            | LyricTime { .. }
            | LyricShift { .. }
            | LyricPaste { .. }
            | LyricImport { .. }
            | ReplaceText { .. } => "Drafting lyrics and markers",
            Restore { .. } | Merge { .. } | Revert { .. } => "Combining versions",
        }
    }
}
