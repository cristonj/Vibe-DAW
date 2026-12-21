//! Lyric lines with word timing and pronunciation. A line is a `Cue` with
//! `lyric` set. Its text is authoritative and `words` times that text.
use super::*;

pub const MAX_WORDS: usize = 512;

/// One sung unit: a word, or a syllable when `joined`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub text: String,
    /// Quarter notes from the line's start.
    pub start: f32,
    /// Quarter notes the word is held.
    pub duration: f32,
    /// How to sing it, in plain respelling or IPA, for example "FY-uh".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub say: String,
    /// Continues the preceding word without a space.
    #[serde(default, skip_serializing_if = "off")]
    pub joined: bool,
    /// Sing this syllable with more weight.
    #[serde(default, skip_serializing_if = "off")]
    pub stress: bool,
    /// Melody note, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<u8>,
}

impl Cue {
    pub fn new(start: f32, text: impl Into<String>, lyric: bool) -> Self {
        Self {
            id: ObjectId::new(),
            start,
            text: text.into(),
            lyric,
            words: SharedList::default(),
            length: 0.,
            singer: String::new(),
        }
    }
    /// When the line ends, if its length or word timing is known.
    pub fn end(&self) -> Option<f32> {
        let words = self
            .words
            .iter()
            .map(|w| w.start + w.duration)
            .fold(0., f32::max);
        let end = self.length.max(words);
        (end > 0.).then_some(self.start + end)
    }
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..=MAX_BEATS).contains(&self.start)
                && self.text.len() <= 4096
                && self.singer.len() <= 256
                && (0.0..=MAX_BEATS).contains(&self.length),
            "Invalid cue"
        );
        ensure!(
            self.words.len() <= MAX_WORDS
                && self.words.windows(2).all(|w| w[0].start <= w[1].start)
                && self
                    .words
                    .iter()
                    .all(|w| (0.0..=MAX_BEATS).contains(&w.start)
                        && (0.0..=MAX_BEATS).contains(&w.duration)
                        && w.text.len() <= 256
                        && w.say.len() <= 256
                        && w.pitch.is_none_or(|p| p < 128)),
            "Invalid lyric timing"
        );
        Ok(())
    }
}
