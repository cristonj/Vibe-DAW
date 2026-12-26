use super::*;

pub fn drum_rows(clip: &Clip) -> Vec<(u8, String)> {
    let mut rows: Vec<_> = DRUMS.iter().map(|(k, s)| (*k, s.to_string())).collect();
    let mut present = [false; 256];
    for &(pitch, _) in &DRUMS {
        present[pitch as usize] = true;
    }
    for n in &clip.notes {
        if !present[n.pitch as usize] {
            present[n.pitch as usize] = true;
            rows.push((
                n.pitch,
                match EXTRA_DRUMS.iter().find(|(pitch, _)| *pitch == n.pitch) {
                    Some((_, name)) => (*name).into(),
                    None => format!("Hit {}", n.pitch),
                },
            ));
        }
    }
    rows
}
pub const DRUMS: [(u8, &str); 8] = [
    (36, "Kick"),
    (38, "Snare"),
    (39, "Clap"),
    (42, "Hat"),
    (46, "Open hat"),
    (45, "Tom"),
    (37, "Rim"),
    (49, "Crash"),
];

/// The rest of the General MIDI kit, for files and drum sounds that use it.
const EXTRA_DRUMS: [(u8, &str); 39] = [
    (35, "Kick 2"),
    (40, "Snare 2"),
    (41, "Floor tom"),
    (43, "Floor tom 2"),
    (44, "Pedal hat"),
    (47, "Perc"),
    (48, "High tom"),
    (50, "High tom 2"),
    (51, "Ride"),
    (52, "China"),
    (53, "Ride bell"),
    (54, "Tambourine"),
    (55, "Splash"),
    (56, "Cowbell"),
    (57, "Crash 2"),
    (58, "Vibraslap"),
    (59, "Ride 2"),
    (60, "High bongo"),
    (61, "Low bongo"),
    (62, "Muted conga"),
    (63, "Open conga"),
    (64, "Low conga"),
    (65, "High timbale"),
    (66, "Low timbale"),
    (67, "High agogo"),
    (68, "Low agogo"),
    (69, "Cabasa"),
    (70, "Shaker"),
    (71, "Short whistle"),
    (72, "Long whistle"),
    (73, "Short guiro"),
    (74, "Long guiro"),
    (75, "Claves"),
    (76, "High block"),
    (77, "Low block"),
    (78, "Muted cuica"),
    (79, "Open cuica"),
    (80, "Muted triangle"),
    (81, "Open triangle"),
];

/// Colors a note can carry besides its track's own.
pub const NOTE_COLORS: u8 = 15;

/// A MIDI pitch with clip-relative start and duration in quarter notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub pitch: u8,
    pub start: f32,
    pub duration: f32,
    pub velocity: f32,
    #[serde(default, skip_serializing_if = "Expression::is_default")]
    pub expression: Expression,
    /// Marks a group of notes. Zero follows the track.
    #[serde(default, skip_serializing_if = "plain")]
    pub color: u8,
}

impl Note {
    pub fn new(pitch: u8, start: f32, duration: f32, velocity: f32) -> Self {
        Self {
            pitch,
            start,
            duration,
            velocity,
            expression: Expression::default(),
            color: 0,
        }
    }
}

/// A region in absolute quarter notes. A sample index refers to the owning project's sample pool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    #[serde(default)]
    pub id: ObjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    pub name: String,
    pub start: f32,
    pub length: f32,
    #[serde(default)]
    pub notes: SharedList<Note>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub sample: Option<usize>,
    #[serde(default)]
    pub offset: f32,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub semitones: f32,
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
    /// Time-stretch, pitch, formant and warp markers for a recording.
    #[serde(default, skip_serializing_if = "Treatment::is_default")]
    pub time: Treatment,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_region: Option<LoopRegion>,
    #[serde(default, skip_serializing_if = "SharedList::none")]
    pub takes: SharedList<Take>,
    /// Pitch bend, CC and aftertouch, sorted by beat.
    #[serde(default, skip_serializing_if = "SharedList::none")]
    pub controls: SharedList<ControlPoint>,
    /// Clips that share a link show the same content. See `edit::sync_links`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<HexId>,
    /// Clips that share a group are selected, moved and cut together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<HexId>,
}

impl Clip {
    pub fn new(name: &str, start: f32, length: f32) -> Self {
        Self {
            id: ObjectId::new(),
            tint: None,
            name: name.into(),
            start,
            length,
            notes: SharedList::default(),
            muted: false,
            sample: None,
            offset: 0.,
            reverse: false,
            repeat: false,
            gain_db: 0.,
            semitones: 0.,
            fade_in: 0.,
            fade_out: 0.,
            time: Treatment::default(),
            loop_region: None,
            takes: SharedList::default(),
            controls: SharedList::default(),
            link: None,
            group: None,
        }
    }
    pub(super) fn check_shape(&self) -> Result<()> {
        ensure!(
            self.name.len() <= 256
                && self.start >= 0.
                && self.length >= 0.01
                && self.end() <= MAX_BEATS,
            "Invalid clip or beyond 4096 quarter notes"
        );
        Ok(())
    }
    pub(super) fn check_performance(&self) -> Result<()> {
        ensure!(
            self.controls.len() <= MAX_CONTROL_POINTS
                && self
                    .controls
                    .iter()
                    .all(|p| (0.0..=MAX_BEATS).contains(&p.beat)
                        && p.control.range().contains(&p.value)
                        && !matches!(p.control, Control::Cc(n) if n > 127)),
            "Invalid performance control"
        );
        for n in &self.notes {
            ensure!(
                n.expression.valid(),
                "Invalid note expression in {}",
                self.name
            );
            ensure!(
                n.pitch < 128
                    && n.start >= 0.
                    && n.start < self.length
                    && (MIN_NOTE_BEATS..=MAX_BEATS).contains(&n.duration)
                    && (0.0..=1.).contains(&n.velocity)
                    && n.color <= NOTE_COLORS,
                "Note [{}, {}, {}, {}] does not fit in {}. It needs a pitch up to 127, a start inside the clip's {} beats and a velocity from 0 to 1",
                n.pitch,
                n.start,
                n.duration,
                n.velocity,
                self.name,
                self.length
            );
        }
        Ok(())
    }
    pub fn end(&self) -> f32 {
        self.start + self.length
    }
    pub fn add(&mut self, pitch: u8, start: f32, duration: f32, velocity: f32) {
        self.notes.push(Note::new(pitch, start, duration, velocity))
    }
}
