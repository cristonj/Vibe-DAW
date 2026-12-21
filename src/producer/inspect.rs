use super::*;
use crate::dsp::analysis::{self, Levels};
use serde_json::{Value, json};
use std::collections::HashMap;
const RATE: u32 = crate::audio::EXPORT_RATE;
/// Long enough to judge a passage and short enough to keep edits flowing.
const CHECK_SECONDS: f64 = 30.;
#[derive(Debug, Deserialize, Default)]
pub(super) struct Range {
    tracks: Option<Vec<usize>>,
    from: Option<f32>,
    to: Option<f32>,
    stems: Option<bool>,
}
#[derive(Debug, Deserialize)]
#[serde(tag = "get", rename_all = "snake_case")]
pub(super) enum Inspect {
    Diff,
    /// Every track, clip and marker with its current ID.
    Outline,
    /// One channel's complete settings.
    Track {
        track: usize,
    },
    /// The checkpoint log of one version, or the current one.
    Versions {
        version: Option<String>,
        limit: Option<usize>,
    },
    /// What differs between two versions, or a version and the draft.
    Changes {
        from: String,
        to: Option<String>,
    },
    Listen(Range),
    Levels(Range),
    Spectrum(Range),
    Masking(Range),
    Compare(Range),
    Problems(Range),
    ClipAudio {
        track: usize,
        clip: usize,
    },
    Pitch {
        track: usize,
        clip: usize,
    },
    Notes {
        track: usize,
        clip: usize,
        from: Option<usize>,
        to: Option<usize>,
    },
    Automation {
        track: usize,
        target: ops::Lane,
    },
    Plugins,
    Samples {
        query: String,
    },
    Lyrics,
}
fn render(
    p: &Project,
    from: f32,
    to: f32,
    solo: &[usize],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<[f32; 2]>> {
    let solo = (!solo.is_empty()).then_some(solo);
    crate::audio::render_range(p, from, to, solo, true, cancel)
}
/// The end of a passage of at most ninety seconds.
fn within(p: &Project, from: f32, to: f32) -> f32 {
    let k = p.clock();
    to.min(k.beat(k.seconds(from.into()) + 90.) as f32)
}
/// Every track, clip and marker by its current ID.
pub(super) fn outline(p: &Project) -> Value {
    let tracks: Vec<_> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let clips: Vec<_> = t
                .clips
                .iter()
                .enumerate()
                .map(|(j, c)| json!([j, c.name, c.start, c.length]))
                .collect();
            json!({"track":i,"name":t.name,"clips":clips})
        })
        .collect();
    let cues: Vec<_> = p
        .cues
        .iter()
        .enumerate()
        .map(|(i, c)| json!([i, c.start, c.text]))
        .collect();
    json!({"clip_fields":["clip","name","start","length"],"tracks":tracks,"cues":cues})
}
type Window = (bool, u32, u32, Option<usize>);
type Measurement = (Levels, [f32; 10]);
#[derive(Default)]
pub(super) struct Cache(HashMap<Window, Measurement>);
impl Cache {
    fn measure(
        &mut self,
        p: &Project,
        before: bool,
        a: f32,
        b: f32,
        id: Option<usize>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Levels, [f32; 10])> {
        ensure!(!cancel(), "Cancelled");
        let key = (before, a.to_bits(), b.to_bits(), id);
        if let Some(v) = self.0.get(&key) {
            return Ok(v.clone());
        }
        let frames = render(p, a, b, id.as_slice(), cancel)?;
        let v = (
            analysis::levels(&frames, RATE),
            analysis::spectrum(&frames, RATE),
        );
        self.0.insert(key, v.clone());
        Ok(v)
    }
    /// Keeps what was measured of the original song.
    pub fn changed(&mut self) {
        self.0.retain(|key, _| key.0)
    }
    /// Compares the changed passage before and after, rendering both at once.
    pub fn check(
        &mut self,
        p: &Project,
        old: &Project,
        (start, end): (f32, f32),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<(String, bool)> {
        let clock = p.clock();
        let longest = clock.beat(clock.seconds(start.into()) + CHECK_SECONDS) as f32;
        let end = end.min(longest).min(p.beats().max(old.beats()));
        let mut original = Self(std::mem::take(&mut self.0));
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| original.measure(old, true, start, end, None, cancel));
            let b = self.measure(p, false, start, end, None, cancel);
            (a.join().expect("Measuring the original failed"), b)
        });
        self.0.extend(original.0);
        let ((a, _), (b, _)) = (a?, b?);
        let prior = slips(old);
        let issues = slips(p)
            .into_iter()
            .filter(|x| !prior.contains(x))
            .collect::<Vec<_>>();
        let silent = a.peak_dbfs.is_some() && b.peak_dbfs.is_none();
        let clips = b.clipped > 0 || b.true_peak_dbfs.is_some_and(|x| x > 0.);
        let db = |v: Option<f32>| v.map_or("n/a".into(), |x| format!("{x:.1}"));
        Ok((
            format!(
                "Checked: beats {start:.1}–{end:.1}, peak {} → {} dBFS, {} → {} LUFS, {} clipped samples{}{}{}",
                db(a.peak_dbfs),
                db(b.peak_dbfs),
                db(a.lufs),
                db(b.lufs),
                b.clipped,
                if clips { " (overload)" } else { "" },
                if silent { ", went silent" } else { "" },
                issues.first().map_or(String::new(), |s| format!(", {s}"))
            ),
            silent || clips || !issues.is_empty(),
        ))
    }
}
/// Slips worth raising on their own. Muting, empty tracks and chromatic notes
/// are musical choices, so those only appear when asked for.
fn slips(p: &Project) -> Vec<String> {
    crate::edit::problems(p)
        .into_iter()
        .filter(|s| {
            ["overlaps", "past the audio", "missing its", "clipped fades"]
                .iter()
                .any(|k| s.contains(k))
        })
        .collect()
}
fn changes(d: &crate::versions::Diff) -> Value {
    json!({"total":d.0.len(),"changes":d.0.iter().take(400).map(|c| json!({"part":c.key,"what":c.label})).collect::<Vec<_>>()})
}
fn entry(e: &crate::versions::Entry) -> Value {
    use crate::versions::Author;
    let c = &e.checkpoint;
    let by = match &c.author {
        Author::Musician => "musician".to_string(),
        Author::Producer { title, .. } => format!("Producer · {title}"),
    };
    json!({"id":e.hash.get(..12),"title":c.summary,"by":by,"time":c.time,"merge":c.parents.len() > 1})
}
impl Inspect {
    /// Reading a dense clip or lane in full allows rewriting it.
    pub fn reveal(&self, p: &Project, scope: &mut Scope) {
        match self {
            Self::Notes { track, clip, .. } => {
                if let Some(c) = p.tracks.get(*track).and_then(|t| t.clips.get(*clip)) {
                    scope.omitted.remove(&c.id.0);
                }
            }
            Self::Automation { track, target } => {
                if let Some(t) = p.tracks.get(*track)
                    && let Ok(target) = target.resolve(t)
                {
                    scope.omitted_lanes.remove(&(t.id.0, target));
                }
            }
            _ => {}
        }
    }
    pub fn audio(&self, p: &Project, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>> {
        let Self::Listen(r) = self else {
            bail!("Expected listen")
        };
        let a = r.from.unwrap_or(0.);
        let b = within(p, a, r.to.unwrap_or(p.beats()));
        ensure!(a >= 0. && a < b && a < 4096., "Invalid listen range");
        let tracks = r.tracks.as_deref().unwrap_or_default();
        ensure!(tracks.iter().all(|&i| i < p.tracks.len()), "Missing track");
        let frames = render(p, a, b, tracks, cancel)?;
        let mut bytes = std::io::Cursor::new(vec![]);
        let mut writer = hound::WavWriter::new(
            &mut bytes,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for [l, r] in frames {
            writer.write_sample(((l + r) * 16383.5) as i16)?
        }
        writer.finalize()?;
        Ok(bytes.into_inner())
    }
    pub fn stage(&self) -> &'static str {
        match self {
            Self::Diff | Self::Changes { .. } => "Compared changes",
            Self::Outline | Self::Track { .. } => "Read the arrangement",
            Self::Versions { .. } => "Read version history",
            Self::Listen(_) => "Listening to the draft",
            Self::Levels(_) => "Checked levels",
            Self::Spectrum(_) => "Checked spectrum",
            Self::Masking(_) => "Checked masking",
            Self::Compare(_) => "Compared the draft",
            Self::Problems(_) => "Checked timing and levels",
            Self::ClipAudio { .. } | Self::Pitch { .. } => "Analyzed a clip",
            Self::Notes { .. } => "Read notes",
            Self::Automation { .. } => "Read automation",
            Self::Plugins => "Checked plug-ins",
            Self::Samples { .. } => "Searched recordings",
            Self::Lyrics => "Read lyrics",
        }
    }
    pub fn run(
        &self,
        p: &Project,
        old: &Project,
        cache: &mut Cache,
        repo: Option<&crate::versions::Repo>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Value> {
        let repo = || repo.context("This song has no version history yet");
        let clip_at = |i: usize, j: usize| {
            p.tracks
                .get(i)
                .and_then(|t| t.clips.get(j))
                .context("Missing clip")
        };
        Ok(match self {
            Self::Diff => changes(&crate::versions::diff(old, p)),
            Self::Outline => outline(p),
            Self::Track { track } => {
                ensure!(*track < p.tracks.len(), "Missing track");
                context::channel(p, *track)
            }
            Self::Versions { version, limit } => {
                let repo = repo()?;
                let status = repo.status()?;
                let log: Vec<_> = repo
                    .log(limit.unwrap_or(30).min(200), version.as_deref())?
                    .into_iter()
                    .map(|e| entry(&e))
                    .collect();
                json!({"current":status.current,"versions":status.branches.keys().collect::<Vec<_>>(),"checkpoints":log})
            }
            Self::Changes { from, to } => {
                let repo = repo()?;
                let from = repo.checkout(from)?;
                let to = match to {
                    Some(to) => repo.checkout(to)?,
                    None => p.clone(),
                };
                changes(&crate::versions::diff(&from, &to))
            }
            Self::Lyrics => json!(context::cues(p)),
            Self::Samples { query } => json!(
                sampling::catalog(query)
                    .into_iter()
                    .take(32)
                    .collect::<Vec<_>>()
            ),
            Self::Automation { track, target } => {
                let t = p.tracks.get(*track).context("Missing track")?;
                json!(t.automation.lane(target.resolve(t)?))
            }
            Self::Plugins => {
                let mut inserts = vec![];
                for (i, t) in p.tracks.iter().enumerate() {
                    for (n, slot) in t.inserts.iter().enumerate() {
                        let mut controls = vec![];
                        if let Some(e) = crate::plugins::lookup(&slot.uid) {
                            for k in &e.controls {
                                controls.push(json!({"id":k.id,"name":k.name,"value":slot.value(k.id).unwrap_or(k.initial),"steps":k.steps}));
                            }
                        }
                        inserts.push(json!({"track":i,"insert":n,"name":slot.name,"bypass":slot.bypass,"parameters":controls}));
                    }
                }
                json!({"installed":crate::plugins::approved().iter().map(|e|json!({"name":e.name,"instrument":e.instrument})).collect::<Vec<_>>(),"inserts":inserts})
            }
            Self::Notes {
                track,
                clip,
                from,
                to,
            } => {
                let c = clip_at(*track, *clip)?;
                let start = from.unwrap_or(0);
                let end = to
                    .unwrap_or(c.notes.len())
                    .min(c.notes.len())
                    .min(start.saturating_add(2000));
                ensure!(start <= end, "Invalid note range");
                json!({"from":start,"to":end,"total":c.notes.len(),"notes":c.notes[start..end].iter().map(|n|(n.pitch,n.start,n.duration,n.velocity)).collect::<Vec<_>>(),
                    "expression":(start..end).filter(|&i|!c.notes[i].expression.is_default()).map(|i|json!([i,c.notes[i].expression])).collect::<Vec<_>>(),
                    "controls":c.controls})
            }
            Self::ClipAudio { track, clip } | Self::Pitch { track, clip } => {
                let c = clip_at(*track, *clip)?;
                let mut song = p.clone();
                song.tracks[*track].clips = vec![c.clone()].into();
                song.tracks[*track].mute = false;
                song.tracks[*track].clips[0].muted = false;
                let f = render(&song, c.start, c.end(), &[*track], cancel)?;
                let mut pitches = vec![];
                let mut segments: Vec<(f32, f32, f32)> = vec![];
                for x in analysis::pitch(&f, RATE) {
                    if let Some(n) = x.midi {
                        pitches.push(n);
                        if let Some(last) = segments.last_mut()
                            && last.2 == n.round()
                            && x.second - last.1 < 0.015
                        {
                            last.1 = x.second + 0.01
                        } else {
                            segments.push((x.second, x.second + 0.01, n.round()))
                        }
                    }
                }
                if matches!(self, Self::Pitch { .. }) {
                    return Ok(json!(segments));
                }
                pitches.sort_by(f32::total_cmp);
                let envelope = f
                    .chunks(f.len().div_ceil(64).max(1))
                    .map(|chunk| chunk.iter().flatten().map(|x| x.abs()).fold(0., f32::max))
                    .collect::<Vec<_>>();
                json!({"seconds":p.clock().span(c.start.into(), c.end().into()),"analyzed_seconds":f.len() as f32/RATE as f32,"tempo":analysis::tempo(&f,RATE,Some(p.bpm)),"transients":analysis::transients(&f,RATE,0.5),"key":analysis::key(&f,RATE),"median_pitch":pitches.get(pitches.len()/2),"silences":analysis::silences(&f,RATE,-50.,0.1),"envelope":envelope})
            }
            Self::Listen(r)
            | Self::Levels(r)
            | Self::Spectrum(r)
            | Self::Masking(r)
            | Self::Compare(r)
            | Self::Problems(r) => {
                let a = r.from.unwrap_or(0.);
                let b = within(p, a, r.to.unwrap_or(p.beats().max(old.beats())));
                ensure!(a >= 0. && a < b && a < 4096., "Invalid range");
                let mut rows = vec![];
                let mut bands = vec![];
                let mut problems = crate::edit::problems(p);
                ensure!(
                    r.tracks
                        .as_ref()
                        .is_none_or(|ids| ids.iter().all(|&id| id < p.tracks.len())),
                    "Missing track"
                );
                let ids = (0..p.tracks.len()).filter(|i| {
                    r.stems != Some(false) && r.tracks.as_ref().is_none_or(|v| v.contains(i))
                });
                for id in std::iter::once(None).chain(ids.map(Some)) {
                    let (l, s) = cache.measure(p, false, a, b, id, cancel)?;
                    if let Some(i) = id {
                        bands.push((i, s));
                        if l.peak_dbfs.is_none() {
                            problems.push(format!("silent track {i}"))
                        }
                    }
                    if l.clipped > 0 {
                        problems.push(format!(
                            "clipping {}",
                            id.map_or("mix".into(), |i| format!("track {i}"))
                        ))
                    }
                    let mut row = json!({"track":id});
                    if !matches!(self, Self::Spectrum(_)) {
                        row["levels"] = json!(l)
                    }
                    if !matches!(self, Self::Levels(_)) {
                        row["spectrum"] = json!(s)
                    }
                    if matches!(self, Self::Compare(_)) && id.is_none_or(|i| i < old.tracks.len()) {
                        let (l, s) = cache.measure(old, true, a, b, id, cancel)?;
                        row["before"] = json!({"levels":l,"spectrum":s});
                    }
                    rows.push(row);
                }
                if matches!(self, Self::Problems(_)) {
                    return Ok(json!(problems));
                }
                if matches!(self, Self::Masking(_)) {
                    let mut pairs = vec![];
                    for (idx, (i, x)) in bands.iter().enumerate() {
                        for (j, y) in &bands[idx + 1..] {
                            for k in 0..10 {
                                let score = x[k].min(y[k]);
                                if score > -70. {
                                    pairs.push((score, i, j, analysis::BANDS[k]))
                                }
                            }
                        }
                    }
                    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
                    pairs.truncate(100);
                    return Ok(json!({"weaker_db_tracks_hz":pairs}));
                }
                json!({"from":a,"to":b,"bands_hz":analysis::BANDS,"rows":rows})
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_small_song() -> Result<()> {
        let mut song = Project::demo();
        song.tracks.truncate(2);
        song.tracks[0].clips[0].length = 0.25;
        let mut cache = Cache::default();
        for get in [
            "levels",
            "spectrum",
            "masking",
            "compare",
            "clip_audio",
            "pitch",
            "notes",
            "automation",
            "plugins",
            "samples",
            "problems",
            "lyrics",
            "diff",
            "outline",
            "track",
            "listen",
        ] {
            let q: Inspect = serde_json::from_value(
                json!({"get":get,"track":0,"clip":0,"target":"volume","query":"bass","from":0,"to":1}),
            )?;
            let v = q.run(&song, &song, &mut cache, None, &|| false)?;
            assert!(v.get("error").is_none(), "{get}");
            if get == "listen" {
                assert!(q.audio(&song, &|| false)?.starts_with(b"RIFF"))
            }
        }
        assert!(render(&song, 0., 1., &[], &|| true).is_err());
        Ok(())
    }
}
