//! Producer selects opaque recording IDs. Only this native worker can resolve
//! them. No provider-supplied URL, shell command, file path or credential.
use super::{
    online,
    sample_catalog::{RECORDINGS, STARTERS},
    sample_render::{self, Hit},
    sample_sources,
};
use crate::{
    files::{MAX_FILE, MAX_FRAMES, Sample},
    model::*,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Per request. The song is bounded by its audio length and file size instead.
const MAX_SOURCES: usize = 256;
const MAX_RENDERS: usize = 384;

pub(super) struct Sampler<'a> {
    pub attachments: &'a [super::attachments::File],
    cache: HashMap<String, (Arc<Sample>, String, Option<String>)>,
    pub cancel: &'a (dyn Fn() -> bool + Sync),
    /// Song history, when the song has one.
    pub repo: Option<crate::versions::Repo>,
    progress: &'a dyn Fn(&'static str),
    pub(super) rendered: Arc<AtomicUsize>,
    /// Whether recordings may come from an online search.
    pub(super) online: bool,
    /// Credit lines for recordings used since the last `credit`.
    owed: Vec<String>,
}
impl<'a> Sampler<'a> {
    pub fn new(cancel: &'a (dyn Fn() -> bool + Sync), progress: &'a dyn Fn(&'static str)) -> Self {
        Self {
            attachments: &[],
            cache: HashMap::new(),
            cancel,
            repo: None,
            progress,
            rendered: Default::default(),
            online: false,
            owed: vec![],
        }
    }
    pub fn repo(&self) -> Result<crate::versions::Repo> {
        self.repo
            .clone()
            .context("This song has no version history yet")
    }
    /// Resolves `project-N` or a library ID. Library recordings download once.
    pub fn find(&mut self, samples: &[Arc<Sample>], source: &str) -> Result<(Arc<Sample>, String)> {
        if let Some(n) = source.strip_prefix("project-") {
            let i = n.parse::<usize>().context("Unknown project recording")?;
            let sample = samples.get(i).context("Missing source recording")?;
            return Ok((sample.clone(), format!("Project sample {}", i + 1)));
        }
        if !self.cache.contains_key(source) {
            // These bound the memory of one request, not what a song may hold.
            let held: usize = self.cache.values().map(|(s, _, _)| s.frames.len()).sum();
            ensure!(
                self.cache.len() < MAX_SOURCES && held < MAX_FRAMES,
                "This request has loaded all the recordings it can. The song itself has room: \
                 finish this reply, then add more in the next message"
            );
            (self.progress)("Finding a recording");
            let found = if let Some(id) = source.strip_prefix("attachment-") {
                let file = self
                    .attachments
                    .get(id.parse::<usize>()?)
                    .context("No such audio attachment in this request")?;
                let used: usize = self.cache.values().map(|(s, _, _)| s.frames.len()).sum();
                (
                    file.recording(MAX_FRAMES.saturating_sub(used))?,
                    file.name.clone(),
                    None,
                )
            } else if online::is(source) {
                ensure!(self.online, "Online samples are off in Settings");
                let (sample, item) = online::load(source, self.cancel)?;
                (sample, item.label(), item.credit())
            } else {
                let item = RECORDINGS
                    .iter()
                    .find(|x| x.id == source)
                    .context("Choose a recording from the sample library")?;
                let sample = sample_sources::load(item, self.cancel)?;
                (
                    sample,
                    format!("{} · {} · CC0", item.name, item.source),
                    None,
                )
            };
            self.cache.insert(source.into(), found);
        }
        let (sample, origin, credit) = self.cache[source].clone();
        self.owed.extend(credit);
        Ok((sample, origin))
    }
    /// Keeps the credits its new recordings ask for with the song.
    pub fn credit(&mut self, p: &mut Project) {
        for line in self.owed.drain(..) {
            if !p.credits.contains(&line) {
                p.credits.push(line);
            }
        }
    }
    pub fn clip(&mut self, original: &Project, p: &mut Project, part: Part) -> Result<String> {
        let Part {
            track,
            name,
            source,
            start,
            length,
            mut hits,
        } = part;
        let t = p.tracks.get_mut(track).context("Missing audio track")?;
        ensure!(
            t.sound == Sound::Audio
                && start >= 0.
                && length >= 0.01
                && start + length <= MAX_BEATS
                && t.fits(start, length, None),
            "Sample clips need empty space on an audio track"
        );
        ensure!(
            !(self.cancel)() && self.rendered.fetch_add(1, Ordering::Relaxed) < MAX_RENDERS,
            "Cancelled, or this request has made {MAX_RENDERS} sample clips. More fit in the next message"
        );
        if hits.is_empty() {
            hits.push(Hit {
                start: 0.,
                duration: length,
                velocity: 0.8,
                offset: 0.,
                semitones: 0.,
                reverse: false,
            });
        }
        let (sample, origin) = self.find(&original.samples, &source)?;
        ensure!(!(self.cancel)(), "Cancelled");
        (self.progress)("Chopping and pitching samples");
        let remaining = MAX_FRAMES.saturating_sub(p.samples.iter().map(|s| s.frames.len()).sum());
        let audio = sample_render::render(&sample, p.bpm, length, &hits, remaining)?;
        let mut clip = Clip::new(&name, start, length);
        clip.sample = Some(p.samples.len());
        p.samples.push(audio);
        t.clips.push(clip);
        let track = t.name.clone();
        room(p)?;
        Ok(format!(
            "{} / {} · {} cuts · {}",
            track,
            name,
            hits.len(),
            origin
        ))
    }
}

/// Keeps the song within what one portable file can hold.
pub(super) fn room(p: &Project) -> Result<()> {
    let frames: usize = p.samples.iter().map(|s| s.frames.len()).sum();
    let bytes: usize = p.samples.iter().map(|s| s.encoded_len()).sum();
    ensure!(
        frames <= MAX_FRAMES && bytes < (MAX_FILE as usize * 3 / 4).saturating_sub(1024 * 1024),
        "Too much audio for a portable Vibe project"
    );
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Part {
    pub track: usize,
    name: String,
    source: String,
    start: f32,
    length: f32,
    #[serde(default)]
    hits: Vec<Hit>,
}

pub(super) fn catalog(request: &str) -> Vec<serde_json::Value> {
    let lower = request.to_lowercase();
    let words: Vec<_> = lower.split_whitespace().take(12).collect();
    // Keep initial context compact. Search the extended index only on demand.
    let mut rows = if words.is_empty() {
        STARTERS.iter().collect::<Vec<_>>()
    } else {
        let mut matches = RECORDINGS
            .iter()
            .filter_map(|r| {
                let name = r.name.to_lowercase();
                let mut terms = format!("{} {} {}", r.id, name, r.tags);
                terms = terms.replace(['-', '_', ','], " ");
                let exact = words
                    .iter()
                    .filter(|&&w| terms.split_whitespace().any(|t| t == w))
                    .count();
                let hits = words
                    .iter()
                    .filter(|&&w| terms.contains(w) || r.id.contains(w))
                    .count();
                if hits == 0 {
                    return None;
                }
                let release = terms
                    .split_whitespace()
                    .any(|w| matches!(w, "rel" | "releases" | "release"));
                let wanted = words.iter().any(|w| w.starts_with("rel"));
                let score = hits * 4
                    + exact * 2
                    + usize::from(name.contains(&lower)) * 3
                    + usize::from(release == wanted) * 3
                    + usize::from(r.id == lower) * 100;
                Some((score, r))
            })
            .collect::<Vec<_>>();
        matches.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        matches.into_iter().map(|(_, r)| r).collect()
    };
    if !words.is_empty() {
        rows.truncate(32);
    }
    rows.iter()
        .map(|r| serde_json::json!([r.id, r.name, r.root]))
        .collect()
}

impl Sampler<'_> {
    /// Audition without adding a track or claiming credit for unused material.
    pub fn audition(
        &mut self,
        samples: &[Arc<Sample>],
        source: &str,
        offset: f32,
        listen: bool,
    ) -> Result<(serde_json::Value, Option<Vec<u8>>)> {
        use crate::dsp::analysis;
        use serde_json::json;
        let previous = self.owed.len();
        let (sample, origin) = self.find(samples, source)?;
        self.owed.truncate(previous);
        ensure!(
            offset.is_finite() && offset >= 0. && offset < sample.seconds(),
            "Choose a position inside this source"
        );
        let rate = sample.rate;
        let start = (offset * rate as f32) as usize;
        let excerpt = &sample.frames[start..sample.frames.len().min(start + 8 * rate as usize)];
        ensure!(!excerpt.is_empty(), "No audio at this offset");
        let mut voiced = analysis::pitch(excerpt, rate)
            .into_iter()
            .filter(|p| p.confidence >= 0.8)
            .filter_map(|p| p.midi)
            .collect::<Vec<_>>();
        voiced.sort_by(f32::total_cmp);
        let median = voiced.get(voiced.len() / 2).copied();
        let stable = median.filter(|m| {
            voiced.len() >= 6
                && voiced.iter().filter(|x| (**x - m).abs() < 0.5).count() * 4 >= voiced.len() * 3
        });
        let root = RECORDINGS
            .iter()
            .find(|r| r.id == source)
            .and_then(|r| r.root);
        let mut hits = analysis::transients(excerpt, rate, 0.5);
        hits.truncate(24);
        let long = excerpt.len() >= rate as usize * 2;
        let data = json!({"source":source,"origin":origin,"duration":sample.seconds(),"offset":offset,
            "seconds":excerpt.len() as f32/rate as f32,"catalog_midi":root,"stable_midi_estimate":stable,
            "check_tuning":stable.zip(root).is_some_and(|(m,r)|(m-f32::from(r)).abs()>0.55),
            "levels":analysis::levels(excerpt,rate),"attacks":hits,
            "tempo":long.then(||analysis::tempo(excerpt,rate,None)),"key":long.then(||analysis::key(excerpt,rate))});
        let wav = listen
            .then(|| super::attachments::mono_wav(excerpt, rate, 24000))
            .transpose()?;
        Ok((data, wav))
    }
}
