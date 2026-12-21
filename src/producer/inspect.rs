use super::*;
use crate::dsp::analysis::{self, Levels};
use serde_json::{Value, json};
use std::collections::HashMap;
const RATE: u32 = 44100;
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
        target: AutomationTarget,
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
    let mut song = p.clone();
    song.repeat = false;
    if !solo.is_empty() {
        for (i, t) in song.tracks.iter_mut().enumerate() {
            t.solo = solo.contains(&i);
        }
    }
    let mut renderer = crate::audio::Renderer::new(&song, RATE, false);
    renderer.seek(from);
    let mut frames = Vec::new();
    for i in 0..(((to - from) * 60. / p.bpm).min(90.) * RATE as f32) as usize {
        if i % 4096 == 0 {
            ensure!(!cancel(), "Cancelled")
        }
        frames.push(renderer.next().unwrap_or_default());
    }
    Ok(frames)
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
    pub fn check(
        &mut self,
        p: &Project,
        old: &Project,
        start: f32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, bool)> {
        let end = p
            .beats()
            .max(old.beats())
            .min(start + 1.5 * p.bpm.min(old.bpm));
        let (a, _) = self.measure(old, true, start, end, None, cancel)?;
        let (b, _) = self.measure(p, false, start, end, None, cancel)?;
        let prior = timing(old);
        let issues = timing(p)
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
fn timing(p: &Project) -> Vec<String> {
    let mut out = vec![];
    for (i, t) in p.tracks.iter().enumerate() {
        let mut clips = t.clips.iter().collect::<Vec<_>>();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        for w in clips.windows(2) {
            let d = w[1].start - w[0].end();
            if d.abs() > 0.001 {
                out.push(format!(
                    "track {i} {} at beat {}",
                    if d < 0. { "overlap" } else { "gap" },
                    w[0].end()
                ))
            }
        }
        for c in clips {
            if let Some(s) = c.sample.and_then(|j| p.samples.get(j))
                && !c.repeat
            {
                let d = c.length * 60. / p.bpm - (s.seconds() - c.offset);
                if d.abs() > 0.05 {
                    out.push(format!(
                        "track {i} beat {}: {}",
                        c.start,
                        if d > 0. {
                            "clip past audio"
                        } else {
                            "audio longer than clip"
                        }
                    ))
                }
            }
        }
    }
    out
}
impl Inspect {
    pub fn audio(&self, p: &Project, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>> {
        let Self::Listen(r) = self else {
            bail!("Expected listen")
        };
        let a = r.from.unwrap_or(0.);
        let b = r.to.unwrap_or(p.beats()).min(a + 1.5 * p.bpm);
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
            Self::Diff => "Compared changes",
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
        cancel: &dyn Fn() -> bool,
    ) -> Result<Value> {
        let clip_at = |i: usize, j: usize| {
            p.tracks
                .get(i)
                .and_then(|t| t.clips.get(j))
                .context("Missing clip")
        };
        Ok(match self {
            Self::Diff => {
                json!({"tempo":[old.bpm,p.bpm],"changed_tracks":(0..old.tracks.len().max(p.tracks.len())).filter(|&i|old.tracks.get(i)!=p.tracks.get(i)).collect::<Vec<_>>(),"cues_changed":old.cues!=p.cues,"meter_changed":old.meter!=p.meter,"master_db":[old.master_db,p.master_db]})
            }
            Self::Lyrics => json!(p.cues.iter().filter(|c| c.lyric).collect::<Vec<_>>()),
            Self::Samples { query } => json!(
                sampling::catalog(query)
                    .into_iter()
                    .take(32)
                    .collect::<Vec<_>>()
            ),
            Self::Automation { track, target } => json!(
                p.tracks
                    .get(*track)
                    .context("Missing track")?
                    .automation
                    .lane(*target)
            ),
            Self::Plugins => {
                let mut inserts = vec![];
                for (i, t) in p.tracks.iter().enumerate() {
                    for slot in t.inserts.iter() {
                        let mut controls = vec![];
                        if let Some(e) = crate::plugins::lookup(&slot.uid) {
                            for k in &e.controls {
                                controls.push(json!({"id":k.id,"name":k.name,"value":slot.value(k.id).unwrap_or(k.initial)}));
                            }
                        }
                        inserts.push(json!({"track":i,"name":slot.name,"parameters":controls}));
                    }
                }
                json!({"installed":crate::plugins::approved().iter().map(|e|&e.name).collect::<Vec<_>>(),"inserts":inserts})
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
                json!({"from":start,"to":end,"total":c.notes.len(),"notes":c.notes[start..end].iter().map(|n|(n.pitch,n.start,n.duration,n.velocity)).collect::<Vec<_>>()})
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
                json!({"seconds":c.length*60./p.bpm,"analyzed_seconds":f.len() as f32/RATE as f32,"tempo":analysis::tempo(&f,RATE,Some(p.bpm)),"transients":analysis::transients(&f,RATE,0.5),"key":analysis::key(&f,RATE),"median_pitch":pitches.get(pitches.len()/2),"silences":analysis::silences(&f,RATE,-50.,0.1),"envelope":envelope})
            }
            Self::Listen(r)
            | Self::Levels(r)
            | Self::Spectrum(r)
            | Self::Masking(r)
            | Self::Compare(r)
            | Self::Problems(r) => {
                let a = r.from.unwrap_or(0.);
                let b =
                    r.to.unwrap_or(p.beats().max(old.beats()))
                        .min(a + 1.5 * p.bpm.min(old.bpm));
                ensure!(a >= 0. && a < b && a < 4096., "Invalid range");
                let mut rows = vec![];
                let mut bands = vec![];
                let mut problems = timing(p);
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
            "listen",
        ] {
            let q: Inspect = serde_json::from_value(
                json!({"get":get,"track":0,"clip":0,"target":"volume","query":"bass","from":0,"to":1}),
            )?;
            let v = q.run(&song, &song, &mut cache, &|| false)?;
            assert!(v.get("error").is_none(), "{get}");
            if get == "listen" {
                assert!(q.audio(&song, &|| false)?.starts_with(b"RIFF"))
            }
        }
        assert!(render(&song, 0., 1., &[], &|| true).is_err());
        Ok(())
    }
}
