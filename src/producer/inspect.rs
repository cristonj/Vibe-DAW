//! Everything Producer can read or measure without changing the song.
use super::{measure::*, *};
use crate::dsp::analysis;
use serde_json::{Value, json};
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
    Attachment {
        id: usize,
        #[serde(default)]
        offset: usize,
    },
    /// Something remembered by name, in full.
    Memory {
        name: String,
    },
    Score {
        tracks: Vec<usize>,
        first: u32,
        last: Option<u32>,
        concert: Option<bool>,
    },
    Audition {
        source: String,
        #[serde(default)]
        offset: f32,
    },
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
        #[serde(default)]
        track: Option<usize>,
        target: ops::Lane,
    },
    Plugins,
    Samples {
        query: String,
        #[serde(default)]
        online: bool,
    },
    Lyrics,
}
/// One clip on its own, through its channel.
pub(super) fn alone(
    p: &Project,
    track: usize,
    clip: usize,
    cancel: Cancel,
) -> Result<Vec<[f32; 2]>> {
    let mut song = p.clone();
    let t = song.tracks.get_mut(track).context("Missing track")?;
    let mut c = t.clips.get(clip).context("Missing clip")?.clone();
    c.muted = false;
    let (from, to) = (c.start, c.end());
    t.clips = vec![c].into();
    t.mute = false;
    render(&song, from, to, &[track], cancel)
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
    let (used_frames, used_bytes) = crate::files::used_audio(p);
    let round2 = |v: f64| (v * 100.).round() / 100.;
    let used_min = crate::files::audio_minutes(used_frames);
    let limit_min = crate::files::max_audio_minutes();
    let audio = json!({
        "used_minutes": round2(used_min),
        "limit_minutes": round2(limit_min),
        "free_minutes": round2((limit_min - used_min).max(0.)),
        "encoded_mb": round2(used_bytes as f64 / (1024. * 1024.)),
        "file_limit_mb": crate::files::MAX_FILE / (1024 * 1024),
    });
    json!({"clip_fields":["clip","name","start","length"],"tracks":tracks,"cues":cues,"audio":audio})
}
/// The levels that decide a mix.
/// People count tracks from 1, tools from 0.
fn from_zero(problem: &str) -> String {
    let track = problem.strip_prefix("Track ").and_then(|s| {
        let (n, rest) = s.split_once(' ')?;
        Some(format!("track {} {rest}", n.parse::<usize>().ok()? - 1))
    });
    track.unwrap_or_else(|| problem.into())
}
fn brief(l: &analysis::Levels) -> Value {
    if l.peak_dbfs.is_none() {
        return json!("silent");
    }
    let mut row = json!({"lufs":tenth(l.lufs),"peak_dbfs":tenth(l.peak_dbfs),
        "crest_db":tenth(l.crest_db),"width_db":tenth(l.width_db)});
    if l.clipped > 0 {
        row["clipped"] = json!(l.clipped)
    }
    // Lower than this, it thins out in mono.
    if l.correlation.is_some_and(|c| c < 0.2) {
        row["correlation"] = json!(l.correlation)
    }
    row
}
pub(super) fn tenth(db: Option<f32>) -> Option<f32> {
    db.map(|x| (x * 10.).round() / 10.)
}
fn changes(d: &crate::versions::Diff) -> Value {
    json!({"total":d.0.len(),"changes":d.0.iter().take(400).map(|c| json!({"part":c.key,"what":c.label})).collect::<Vec<_>>()})
}
fn entry(e: &crate::versions::Entry) -> Value {
    use crate::versions::Author;
    let c = &e.checkpoint;
    let by = match &c.author {
        Author::Musician => "musician".to_string(),
        Author::Producer { title, .. } => format!("Cue · {title}"),
    };
    json!({"id":e.hash.get(..12),"title":c.summary,"by":by,"time":c.time,"parents":c.parents,"merge":c.parents.len() > 1})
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
                if let Some(i) = *track
                    && let Ok((_, target, _)) = target.find(p, *track)
                {
                    scope.omitted_lanes.remove(&(p.tracks[i].id.0, target));
                }
            }
            _ => {}
        }
    }
    /// Every passage this query measures: the mix, then its tracks unless `stems` is off.
    pub fn passages(&self, p: &Project, old: &Project) -> Vec<Passage> {
        let (Self::Listen(r)
        | Self::Levels(r)
        | Self::Spectrum(r)
        | Self::Masking(r)
        | Self::Compare(r)
        | Self::Problems(r)) = self
        else {
            return vec![];
        };
        let from = r.from.unwrap_or(0.);
        let to = within(p, from, r.to.unwrap_or(p.beats().max(old.beats())));
        // A listener hears the balance, so the breakdown is there only when asked for.
        let stems = r.stems.unwrap_or(!matches!(self, Self::Listen(_)));
        let tracks = (0..p.tracks.len())
            .filter(|i| stems && r.tracks.as_ref().is_none_or(|v| v.contains(i)));
        std::iter::once(None)
            .chain(tracks.map(Some))
            .flat_map(|track| {
                let compared =
                    matches!(self, Self::Compare(_)) && track.is_none_or(|i| i < old.tracks.len());
                let passage = |original| Passage {
                    original,
                    from,
                    to,
                    track,
                };
                std::iter::once(passage(false)).chain(compared.then(|| passage(true)))
            })
            .collect()
    }
    pub fn audio(&self, p: &Project, cancel: Cancel) -> Result<Vec<u8>> {
        let Self::Listen(r) = self else {
            bail!("Expected listen")
        };
        let a = r.from.unwrap_or(0.);
        let b = heard(p, a, r.to.unwrap_or(p.beats()));
        ensure!(a >= 0. && a < b && a < 4096., "Invalid listen range");
        let tracks = r.tracks.as_deref().unwrap_or_default();
        ensure!(tracks.iter().all(|&i| i < p.tracks.len()), "Missing track");
        attachments::mono_wav(&render(p, a, b, tracks, cancel)?, RATE, 24_000)
    }
    pub fn stage(&self) -> &'static str {
        match self {
            Self::Memory { .. } => "Read what it remembered",
            Self::Score { .. } => "Read sheet music",
            Self::Audition { .. } => "Checked a recording",
            Self::Attachment { .. } => "Read an attachment",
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
            Self::Samples { online: true, .. } => "Searching for sounds online",
            Self::Samples { .. } => "Searched recordings",
            Self::Lyrics => "Read lyrics",
        }
    }
    pub fn run(
        &self,
        p: &Project,
        old: &Project,
        cache: &Cache,
        repo: Option<&crate::versions::Repo>,
        cancel: Cancel,
    ) -> Result<Value> {
        let repo = || repo.context("This song has no version history yet");
        let clip_at = |i: usize, j: usize| {
            p.tracks
                .get(i)
                .and_then(|t| t.clips.get(j))
                .context("Missing clip")
        };
        Ok(match self {
            Self::Score {
                tracks,
                first,
                last,
                concert,
            } => crate::studio::inspect_score(p, tracks, *first, *last, *concert)?,
            Self::Audition { .. } => bail!("Audition through the inspect tool"),
            Self::Attachment { .. } | Self::Memory { .. } => bail!("Nothing to read here"),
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
            Self::Samples {
                query,
                online: true,
            } => super::online::search(query, cancel)?,
            Self::Samples { query, .. } => json!(sampling::catalog(query)),
            Self::Automation { track, target } => {
                let (i, target, _) = target.find(p, *track)?;
                json!(p.lanes(i).and_then(|a| a.lane(target)))
            }
            Self::Plugins => {
                let mut inserts = vec![];
                for (i, t) in p.tracks.iter().enumerate() {
                    for (n, slot) in t.inserts.iter().enumerate() {
                        let mut controls = vec![];
                        if let Some(e) = crate::plugins::lookup(&slot.uid) {
                            for k in &e.controls {
                                controls.push(json!({"id":k.id,"name":k.name,"value":slot.shown(k.id).unwrap_or(k.initial),"steps":k.steps}));
                            }
                        }
                        inserts.push(json!({"track":i,"insert":n,"name":slot.name,"bypass":slot.bypass,"preset":slot.preset.as_ref().map(|p|&p.name),"parameters":controls}));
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
                let f = alone(p, *track, *clip, cancel)?;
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
                let passages = self.passages(p, old);
                let first = passages.first().context("Invalid range")?;
                let (a, b) = (first.from, first.to);
                ensure!(a >= 0. && a < b && a < 4096., "Invalid range");
                ensure!(
                    r.tracks
                        .as_ref()
                        .is_none_or(|ids| ids.iter().all(|&id| id < p.tracks.len())),
                    "Missing track"
                );
                let measured = cache.measure(p, old, &passages, cancel)?;
                let find = |original, track| {
                    let at = passages
                        .iter()
                        .position(|x| (x.original, x.track) == (original, track));
                    at.map(|i| &measured[i])
                };
                let mut rows = vec![];
                let mut bands = vec![];
                let found = crate::edit::problems(p);
                let mut problems: Vec<_> = found.iter().map(|s| from_zero(s)).collect();
                for (passage, m) in passages.iter().zip(&measured) {
                    if passage.original {
                        continue;
                    }
                    let id = passage.track;
                    if let Some(i) = id {
                        bands.push((i, m.bands));
                        if m.levels.peak_dbfs.is_none() {
                            problems.push(format!("track {i} is silent in this passage"))
                        }
                    }
                    if m.levels.clipped > 0 {
                        problems.push(format!(
                            "clipping {}",
                            id.map_or("mix".into(), |i| format!("track {i}"))
                        ))
                    }
                    let whole = |bands: &[f32; 10]| json!(bands.map(f32::round));
                    let mut row = json!({"track":id.map_or(json!("mix"), |i| json!(i))});
                    if !matches!(self, Self::Spectrum(_)) {
                        row["levels"] = brief(&m.levels)
                    }
                    if !matches!(self, Self::Levels(_)) {
                        row["spectrum"] = whole(&m.bands)
                    }
                    if let Some(m) = find(true, id) {
                        row["before"] =
                            json!({"levels":brief(&m.levels),"spectrum":whole(&m.bands)});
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
                    pairs.truncate(12);
                    let pair = |(db, a, b, hz): &(f32, &usize, &usize, f32)| json!({"tracks":[a,b],"hz":hz,"weaker_db":db.round()});
                    return Ok(pairs.iter().map(pair).collect());
                }
                let mut out = json!({"from":a,"to":b,"rows":rows});
                if !matches!(self, Self::Levels(_)) {
                    out["bands_hz"] = json!(analysis::BANDS)
                }
                out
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
        let cache = Cache::default();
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
            let v = q.run(&song, &song, &cache, None, &|| false)?;
            assert!(v.get("error").is_none(), "{get}");
            if get == "listen" {
                assert!(q.audio(&song, &|| false)?.starts_with(b"RIFF"))
            }
        }
        assert!(render(&song, 0., 1., &[], &|| true).is_err());
        Ok(())
    }
    /// Every tool call holds up the agent, so each one is timed on a full song.
    #[test]
    #[ignore = "performance test, run separately in release mode"]
    fn every_query_on_a_full_song() -> Result<()> {
        let path = std::path::Path::new("examples/last-light/last-light.vibe");
        let (song, _) = crate::files::load(path)?;
        let mut slow = vec![];
        for q in [
            json!({"get":"levels","from":0,"to":32,"stems":false}),
            json!({"get":"levels","from":0,"to":32}),
            json!({"get":"spectrum","from":0,"to":32}),
            json!({"get":"masking","from":0,"to":32}),
            json!({"get":"compare","from":0,"to":32}),
            json!({"get":"problems","from":0,"to":32}),
            json!({"get":"listen","from":0,"to":32}),
            json!({"get":"clip_audio","track":2,"clip":0}),
            json!({"get":"clip_audio","track":0,"clip":0}),
            json!({"get":"pitch","track":0,"clip":0}),
            json!({"get":"notes","track":0,"clip":0}),
            json!({"get":"automation","track":0,"target":"volume"}),
            json!({"get":"samples","query":"kick"}),
            json!({"get":"plugins"}),
            json!({"get":"outline"}),
            json!({"get":"diff"}),
        ] {
            let query: Inspect = serde_json::from_value(q.clone())?;
            let start = std::time::Instant::now();
            let size = query
                .run(&song, &song, &Cache::default(), None, &|| false)?
                .to_string()
                .len();
            if matches!(query, Inspect::Listen(_)) {
                query.audio(&song, &|| false)?;
            }
            let took = start.elapsed();
            println!("{took:>9.0?} {size:>6} bytes  {q}");
            if took.as_millis() > 2500 {
                slow.push(q)
            }
        }
        assert!(slow.is_empty(), "Too slow: {slow:?}");
        Ok(())
    }
}
