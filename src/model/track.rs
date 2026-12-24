use super::*;

/// Built-in track voice, stored by its lowercase name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    Keys,
    Bass,
    Pad,
    Pluck,
    Lead,
    Bell,
    Drums,
    Audio,
}

impl Sound {
    pub const SYNTHS: [Self; 7] = [
        Self::Keys,
        Self::Bass,
        Self::Pad,
        Self::Pluck,
        Self::Lead,
        Self::Bell,
        Self::Drums,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "Electric keys",
            Self::Bass => "Sub bass",
            Self::Pad => "Silk pad",
            Self::Pluck => "Plucked strings",
            Self::Lead => "Saw lead",
            Self::Bell => "Glass bell",
            Self::Drums => "Drum machine",
            Self::Audio => "Audio",
        }
    }
}

/// A channel or bus with its own clips, routing, insert rack and automation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    #[serde(default)]
    pub bus: bool,
    #[serde(default)]
    pub routing: Routing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    #[serde(default)]
    pub id: ObjectId,
    pub name: String,
    pub sound: Sound,
    pub clips: SharedList<Clip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_color: Option<[u8; 3]>,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub cutoff: f32,
    pub drive: f32,
    pub delay: f32,
    pub space: f32,
    #[serde(default, skip_serializing_if = "Automation::is_empty")]
    pub automation: Automation,
    #[serde(default, skip_serializing_if = "rack_empty")]
    pub inserts: SharedList<crate::plugins::Slot>,
    /// EQ, dynamics, delay, reverb and stereo tools.
    #[serde(default, skip_serializing_if = "ChannelFx::is_default")]
    pub fx: ChannelFx,
    /// A sampled instrument that replaces the built-in voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampler: Option<Box<Sampler>>,
    /// Changes to the built-in voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Frozen>,
    /// Switched off: no sound and no processing, regardless of solo.
    #[serde(default, skip_serializing_if = "off")]
    pub disabled: bool,
    /// Overrides the song swing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<f32>,
    /// Tracks with the same folder name sit together. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyswitches: Vec<Keyswitch>,
}
fn rack_empty(rack: &SharedList<crate::plugins::Slot>) -> bool {
    rack.is_empty()
}

impl Track {
    pub(super) fn modern(&self) -> bool {
        !self.fx.is_default()
            || self.sampler.is_some()
            || self.frozen.is_some()
            || self.disabled
            || self.swing.is_some()
            || self.routing.modern()
            || !self.folder.is_empty()
            || !self.keyswitches.is_empty()
            || self.automation.modern()
            || self.clips.iter().any(|c| {
                !c.time.is_default()
                    || c.loop_region.is_some()
                    || !c.takes.is_empty()
                    || !c.controls.is_empty()
                    || c.link.is_some()
                    || c.group.is_some()
                    || c.notes
                        .iter()
                        .any(|n| !n.expression.is_default() || n.color != 0)
            })
    }
    /// Changes the instrument. What was set up for the one before goes.
    pub(crate) fn play(&mut self, sound: Sound) {
        self.sound = sound;
        self.sampler = None;
        self.tone = None;
    }
    pub(crate) fn duplicate_channel(&self) -> Self {
        let mut t = self.clone();
        t.id = ObjectId::new();
        for c in &mut t.clips {
            c.id = ObjectId::new()
        }
        for l in &mut t.automation.0 {
            l.id = ObjectId::new()
        }
        for i in &mut t.inserts {
            i.id = ObjectId::new()
        }
        t
    }
    pub(crate) fn channel_id(&self) -> u64 {
        self.id.0
    }
    pub fn same_identity(&self, other: &Self) -> bool {
        self.id.0 == other.id.0
    }
    // A shared boundary is valid. The single-lane editor must never hide an
    // existing region by stacking a new one over it. Preserve imports verbatim.
    pub fn fits(&self, start: f32, length: f32, moving: Option<usize>) -> bool {
        !self.bus
            && start >= 0.
            && length >= 0.01
            && start + length <= MAX_BEATS
            && self
                .clips
                .iter()
                .enumerate()
                .all(|(i, c)| Some(i) == moving || c.end() <= start || c.start >= start + length)
    }
    pub fn new(name: &str, sound: Sound) -> Self {
        Self {
            id: ObjectId::new(),
            bus: false,
            routing: Routing::default(),
            tint: None,
            name: name.into(),
            sound,
            clips: SharedList::default(),
            strip_color: None,
            volume_db: -6.,
            pan: 0.,
            mute: false,
            solo: false,
            cutoff: 18000.,
            drive: 0.,
            delay: 0.,
            space: 0.,
            automation: Automation::default(),
            inserts: SharedList::default(),
            fx: ChannelFx::default(),
            sampler: None,
            tone: None,
            frozen: None,
            disabled: false,
            swing: None,
            folder: String::new(),
            keyswitches: vec![],
        }
    }
}
