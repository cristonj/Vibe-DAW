//! Only songs explicitly put in the Connect folder are accessible. The wire
//! accepts opaque IDs and revisions, never file paths or native commands.
use super::*;
use crate::files;
use sha2::{Digest, Sha256};
use std::fs;

pub(super) struct Library(pub(super) PathBuf);
pub(super) fn score_tracks(cmd: &mut Value) -> Result<Option<Vec<usize>>> {
    let mut tracks: Option<Vec<usize>> = serde_json::from_value(cmd["tracks"].take())?;
    if let Some(t) = &mut tracks {
        t.sort_unstable();
        t.dedup();
        ensure!(t.len() <= 256, "Too many tracks");
    }
    Ok(tracks)
}
impl Library {
    pub(super) fn new() -> Result<Self> {
        let dir = std::env::home_dir()
            .context("Home folder unavailable")?
            .join("Music/Vibe Connect");
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
    pub(super) fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            id.len() == 32 && id.bytes().all(|x| x.is_ascii_hexdigit()),
            "Invalid song identifier"
        );
        Ok(self.0.join(format!("{id}.vibe")))
    }
    pub(super) fn read(&self, id: &str) -> Result<(Value, Vec<u8>)> {
        let path = self.path(id)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.is_file(), "Expected a shared project");
        let bytes = files::read_limited(&path, files::MAX_FILE)?;
        #[derive(Deserialize)]
        struct Head {
            project: Name,
        }
        #[derive(Deserialize)]
        struct Name {
            name: String,
            bpm: f32,
        }
        let Head {
            project: Name { name, bpm },
        } = serde_json::from_slice(&bytes)?;
        let updated = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        let rev = format!("{:x}", Sha256::digest(&bytes));
        Ok((
            json!({"id":id,"revision":rev,"name":name,"bpm":bpm,"legacy":false,"updatedAt":updated}),
            bytes,
        ))
    }

    // Only list responses may reuse metadata. Opening and writing a song
    // always verify its revision against the actual bytes on disk.
    fn listing(&self, id: &str) -> Result<Value> {
        use std::{
            collections::HashMap,
            sync::{LazyLock, Mutex},
            time::SystemTime,
        };
        type Entries = HashMap<PathBuf, ((u64, SystemTime, Option<SystemTime>), Value)>;
        static HEADS: LazyLock<Mutex<Entries>> = LazyLock::new(Default::default);
        let path = self.path(id)?;
        let stamp = || -> Result<_> {
            let m = fs::symlink_metadata(&path)?;
            ensure!(m.is_file(), "Expected a shared project");
            Ok((m.len(), m.modified()?, m.created().ok()))
        };
        let before = stamp()?;
        if let Some((_, head)) = HEADS
            .lock()
            .unwrap()
            .get(&path)
            .filter(|(s, _)| *s == before)
        {
            return Ok(head.clone());
        }
        let (head, _) = self.read(id)?;
        if stamp()? == before {
            let mut cache = HEADS.lock().unwrap();
            if cache.len() >= 2000 {
                cache.clear();
            }
            cache.insert(path, (before, head.clone()));
        }
        Ok(head)
    }

    pub(super) fn execute(&self, cmd: &mut Value) -> Result<Vec<u8>> {
        let id = cmd["id"].as_str().unwrap_or_default().to_owned();
        let revision = cmd["revision"].clone();
        match cmd["type"].as_str() {
            Some("song.new") => self.create(cmd),
            Some("list") => {
                let mut items = vec![];
                for entry in fs::read_dir(&self.0)?.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "vibe")
                        && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                        && let Ok(item) = self.listing(id)
                    {
                        items.push(item);
                        ensure!(items.len() <= 1000, "Too many shared projects");
                    }
                }
                items.sort_by_key(|item| std::cmp::Reverse(item["updatedAt"].as_u64()));
                encode(json!({"type":"result","items":items}))
            }
            Some("open") if cmd["local"] != true => {
                let (head, bytes) = self.read(&id)?;
                ensure!(
                    head["revision"] == revision,
                    "The song changed. Refresh the project list."
                );
                let file: Value = serde_json::from_slice(&bytes)?;
                encode(json!({"type":"result","file":file}))
            }
            Some("save") => {
                let new = cmd["id"].is_null();
                let id = if new {
                    format!("{:032x}", u128::from_le_bytes(random()?))
                } else {
                    id
                };
                let path = self.path(&id)?;
                let (project, legacy) = files::from_cloud(cmd["file"].take())?;
                ensure!(!legacy, "Only desktop songs can be shared");
                files::save_checked(&project, &path, || {
                    if new {
                        ensure!(!path.try_exists()?, "Project already exists");
                    } else {
                        ensure!(
                            self.read(&id)?.0["revision"] == revision,
                            "Another device changed this song. Save a copy or reopen the latest version."
                        );
                    }
                    Ok(())
                })?;
                encode(json!({"type":"result","item":self.read(&id)?.0}))
            }
            Some("score") => {
                let tracks = score_tracks(cmd)?;
                let (head, project) = self.load(&id)?;
                encode(score::ranged(&head["revision"], project, tracks, cmd)?)
            }
            _ => bail!("Unsupported Connect operation"),
        }
    }
}
use crate::{
    audio::{EXPORT_RATE, render_range},
    model::Project,
};

/// 15 minutes of 48 kHz stereo WAV is about 230 MB as base64.
const PREVIEW_SECONDS: f64 = 15. * 60.;
/// Oldest renders go first once the cache passes this size.
const PREVIEW_CACHE: usize = 384 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Previews(Vec<(String, Value, Vec<u8>)>);

impl Library {
    pub(super) fn check(&self, id: &str) -> Result<()> {
        ensure!(
            fs::symlink_metadata(self.path(id)?)?.is_file(),
            "Expected a shared project"
        );
        Ok(())
    }
    pub(super) fn load(&self, id: &str) -> Result<(Value, Project)> {
        let (head, bytes) = self.read(id)?;
        Ok((head, files::from_cloud(serde_json::from_slice(&bytes)?)?.0))
    }
    pub(super) fn song(&self, id: &str) -> Result<Vec<u8>> {
        let (head, p) = self.load(id)?;
        encode(json!({"type":"result","song":summary(&head,&p)}))
    }
    pub(super) fn preview(
        &self,
        id: &str,
        revision: &Value,
        cache: &Mutex<Previews>,
    ) -> Result<Vec<u8>> {
        // Serialize expensive renders separately from pairing and library writes.
        let mut cache = cache.lock().unwrap();
        let (head, bytes) = self.read(id)?;
        ensure!(
            head["revision"] == *revision,
            "The song changed. Refresh the project list."
        );
        if let Some((_, _, data)) = cache
            .0
            .iter()
            .find(|(key, r, _)| key == id && r == revision)
        {
            return Ok(data.clone());
        }
        let p = files::from_cloud(serde_json::from_slice(&bytes)?)?.0;
        let end = end(&p);
        ensure!(
            p.clock().seconds(end.into()) <= PREVIEW_SECONDS,
            "Phone previews stop at 15 minutes. Export this song on the computer."
        );
        let frames = render_range(&p, 0., end, None, true, &|| false)?;
        let audio = base64::engine::general_purpose::STANDARD.encode(wav(&frames)?);
        let data = encode(
            json!({"type":"result","revision":revision,"format":"wav","rate":EXPORT_RATE,"channels":2,"audio":audio}),
        )?;
        cache.0.retain(|(key, _, _)| key != id);
        while !cache.0.is_empty()
            && cache.0.iter().map(|e| e.2.len()).sum::<usize>() + data.len() > PREVIEW_CACHE
        {
            cache.0.remove(0);
        }
        if data.len() <= PREVIEW_CACHE {
            cache.0.push((id.into(), revision.clone(), data.clone()));
        }
        Ok(data)
    }
}

fn end(p: &Project) -> f32 {
    p.tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.end()))
        .chain(p.cues.iter().map(|c| c.end().unwrap_or(c.start)))
        .fold(0., f32::max)
}
pub(super) fn summary(head: &Value, p: &Project) -> Value {
    let clock = p.clock();
    let sec = |b: f32| clock.seconds(b.into());
    let meter = p.meter.signature_at(0.);
    let mut sections = vec![];
    let mut lyrics = vec![];
    for c in &p.cues {
        let start = sec(c.start);
        if !c.lyric {
            sections.push(json!({"start":start,"text":c.text}));
            continue;
        }
        let words=c.words.iter().map(|w|{let b=c.start+w.start;
 json!({"text":w.text,"start":sec(b),"end":sec(b+w.duration),"say":w.say,"joined":w.joined,"stress":w.stress,"pitch":w.pitch})}).collect::<Vec<_>>();
        lyrics.push(json!({"cueId":format!("{:016x}",c.id.0),"start":start,"end":sec(c.end().unwrap_or(c.start)),"text":c.text,"singer":c.singer,"words":words}));
    }
    let mut remaining = 2000;
    let mut truncated = false;
    let mut tracks = Vec::with_capacity(p.tracks.len());
    for (index, t) in p.tracks.iter().enumerate() {
        let kind = if t.bus {
            "bus"
        } else if t.sound == crate::model::Sound::Audio
            || t.clips.iter().any(|c| c.sample.is_some())
        {
            "audio"
        } else {
            "midi"
        };
        let [r, g, b, _] = crate::skin::tint(t.tint, crate::skin::color(index)).to_array();
        let mut clips = Vec::with_capacity(t.clips.len());
        for c in &t.clips {
            let mut clip = json!({"name":c.name,"start":sec(c.start),"end":sec(c.end()),"startBeat":c.start,"beats":c.length});
            if let Some([r, g, b]) = c.tint {
                clip["color"] = json!(format!("#{r:02x}{g:02x}{b:02x}"));
            }
            if let Some(sample) = c.sample.and_then(|i| p.samples.get(i)) {
                let data = crate::dsp::stretch::ready(sample, c, &clock).unwrap_or_else(|| {
                    crate::dsp::stretch::Prepared {
                        sample: sample.clone(),
                        offset: c.offset.into(),
                        reversed: false,
                        looped: None,
                    }
                });
                let audio = crate::audio::Recording::prepared(data, c);
                let length = sec(c.end()) - sec(c.start);
                let step = length / 64.;
                let peaks = (0..64)
                    .map(|i| {
                        let peak = audio
                            .peak(f64::from(i) * step, f64::from(i + 1) * step, length)
                            .min(1.);
                        (peak * 1000.).round() / 1000.
                    })
                    .collect::<Vec<_>>();
                clip["peaks"] = json!(peaks);
            } else {
                truncated |= c.notes.len() > remaining;
                clip["notes"] = Value::Array(
                    crate::panel::remote::notes(&clock, c)
                        .zip(c.notes.iter())
                        .take(remaining)
                        .enumerate()
                        .map(|(i, (mut v, n))| {
                            v["beat"] = json!(n.start);
                            v["duration"] = json!(n.duration);
                            v["index"] = json!(i);
                            v
                        })
                        .collect(),
                );
                remaining = remaining.saturating_sub(c.notes.len());
            }
            clips.push(clip);
        }
        let sound = if t.sound == crate::model::Sound::Pluck {
            json!("strings")
        } else {
            json!(t.sound)
        };
        tracks.push(json!({"name":t.name,"sound":sound,"kind":kind,"color":format!("#{r:02x}{g:02x}{b:02x}"),"volumeDb":t.volume_db,"solo":t.solo,"bus":t.bus,"pan":t.pan,"muted":t.mute,"clips":clips}));
    }
    let tempo: Vec<_> = std::iter::once(json!({"beat":0,"second":0,"bpm":clock.bpm_at(0.)}))
        .chain(
            p.tempo
                .iter()
                .filter(|t| t.beat > 0.)
                .map(|t| json!({"beat":t.beat,"second":sec(t.beat),"bpm":t.bpm,"ramp":t.ramp})),
        )
        .collect();
    json!({"truncated":truncated,"id":head["id"],"revision":head["revision"],"name":p.name,"bpm":p.bpm,"key":p.key,"meter":[meter.numerator,meter.denominator],"tempo":tempo,"meters":p.meter.changes(),"duration":sec(end(p)),"sections":sections,"lyrics":lyrics,"tracks":tracks})
}
fn wav(frames: &[[f32; 2]]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut writer = hound::WavWriter::new(
        std::io::Cursor::new(&mut bytes),
        hound::WavSpec {
            channels: 2,
            sample_rate: EXPORT_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for sample in frames.iter().flatten() {
        writer.write_sample((sample.clamp(-1., 1.) * 32767.).round() as i16)?;
    }
    writer.finalize()?;
    Ok(bytes)
}
#[test]
fn timed_summary() {
    use crate::model::{Cue, Word};
    let mut p = Project {
        bpm: 120.,
        ..Default::default()
    };
    p.tracks.clear();
    p.cues.push(Cue::new(2., "Verse", false));
    let mut line = Cue::new(4., "Hold", true);
    line.words.push(Word {
        text: "Hold".into(),
        start: 1.,
        duration: 2.,
        ..Default::default()
    });
    p.cues.push(line);
    let s = summary(&json!({}), &p);
    assert_eq!(s["sections"][0]["start"], 1.);
    assert_eq!(s["lyrics"][0]["words"][0]["start"], 2.5);
    assert_eq!(s["duration"], 3.5);
}
#[test]
fn stereo_pcm() -> Result<()> {
    let bytes = wav(&[[1., -1.]])?;
    let mut reader = hound::WavReader::new(bytes.as_slice())?;
    assert_eq!(reader.spec().sample_rate, EXPORT_RATE);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(
        reader.samples::<i16>().collect::<hound::Result<Vec<_>>>()?,
        [32767, -32767]
    );
    Ok(())
}
#[test]
#[ignore = "performance test, run separately in release mode"]
fn listing_songs_with_recordings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let library = Library(tmp.path().into());
    let mut p = crate::model::Project::default();
    let frames = (0..48_000 * 60)
        .map(|i: i32| [(i % 977) as f32 / 977., (i % 613) as f32 / 613.])
        .collect();
    let audio = files::Sample::from_frames(frames, 48_000)?;
    files::add_sample(&mut p, "Vocal", audio, 0.)?;
    for i in 0..10 {
        files::save(&p, &library.path(&format!("{i:032x}"))?)?;
    }
    for pass in 0..3 {
        let now = std::time::Instant::now();
        library.execute(&mut json!({"type":"list"}))?;
        println!("List {pass} of 10 one-minute songs: {:.2?}", now.elapsed());
    }
    Ok(())
}
pub(super) fn beats(p: &Project, cmd: &Value, snippet: bool) -> Result<(f32, f32)> {
    let clock = p.clock();
    let end = clock.seconds(p.beats().into());
    let from = if !snippet && cmd["from"].is_null() {
        0.
    } else {
        cmd["from"].as_f64().context("Missing start time")?
    };
    let to = if !snippet && cmd["to"].is_null() {
        end
    } else {
        cmd["to"].as_f64().context("Missing end time")?
    };
    ensure!(
        from >= 0. && to > from && from < end && (!snippet || to - from <= 60.),
        "Invalid time range"
    );
    Ok((
        clock.beat(from) as f32,
        clock.beat(if snippet { to } else { to.min(end) }) as f32,
    ))
}

impl Library {
    pub(super) fn snippet(
        &self,
        id: &str,
        cmd: &Value,
        proposal: Option<Project>,
        cache: &Mutex<Previews>,
    ) -> Result<Vec<u8>> {
        let current = proposal.is_none();
        ensure!(
            cmd["version"] == if current { "current" } else { "proposal" },
            "Invalid snippet version"
        );
        let track: Option<usize> = serde_json::from_value(cmd["track"].clone())?;
        let mut cache = cache.lock().unwrap();
        let (head, bytes) = self.read(id)?;
        let revision = &head["revision"];
        ensure!(
            revision == &cmd["revision"],
            "The song changed. Refresh the project list."
        );
        let key = format!(
            "snippet/{id}/{}/{}/{}",
            cmd["track"], cmd["from"], cmd["to"]
        );
        if current
            && let Some((_, _, data)) = cache.0.iter().find(|(k, r, _)| k == &key && r == revision)
        {
            return Ok(data.clone());
        }
        let p = match proposal {
            Some(p) => p,
            None => files::from_cloud(serde_json::from_slice(&bytes)?)?.0,
        };
        let (a, b) = beats(&p, cmd, true)?;
        let frames = render_range(
            &p,
            a,
            b,
            track.as_ref().map(std::slice::from_ref),
            true,
            &|| false,
        )?;
        let audio = base64::engine::general_purpose::STANDARD.encode(wav(&frames)?);
        let data = encode(
            json!({"type":"result","revision":revision,"format":"wav","rate":EXPORT_RATE,"channels":2,"audio":audio}),
        )?;
        if current {
            cache.0.retain(|(k, _, _)| !k.starts_with("snippet/"));
            cache.0.push((key, revision.clone(), data.clone()));
        }
        Ok(data)
    }
}

#[test]
fn phone_seconds_follow_tempo() {
    let mut p = Project::demo();
    p.bpm = 120.;
    p.tempo = vec![crate::model::TempoChange {
        beat: 2.,
        bpm: 60.,
        ramp: false,
    }]
    .into();
    assert_eq!(
        beats(&p, &json!({"from":0.5,"to":2.}), true).unwrap(),
        (1., 3.)
    );
    assert!(beats(&p, &json!({"from":0,"to":61}), true).is_err());
    let data = summary(&Value::Null, &p);
    assert_eq!(data["tempo"][1]["second"], 1.);
    assert_eq!(data["tempo"][1]["bpm"], 60.);
    assert_eq!(data["meters"][0]["bar"], 1);
    p.tracks[0].tint = None;
    p.tracks[0].clips[0].tint = Some([0x14, 0xdb, 0x4f]);
    let view = summary(&Value::Null, &p);
    assert_eq!(view["tracks"][0]["color"], "#a567ff");
    assert_eq!(view["tracks"][0]["clips"][0]["color"], "#14db4f");
}
#[test]
fn phone_note_budget() {
    let mut p = Project::demo();
    let c = &mut p.tracks[0].clips[0];
    c.notes = vec![c.notes[0]; 2001].into();
    let song = summary(&Value::Null, &p);
    assert_eq!(song["truncated"], true);
    assert_eq!(
        song["tracks"][0]["clips"][0]["notes"]
            .as_array()
            .unwrap()
            .len(),
        2000
    );
    assert_eq!(song["tracks"][1]["clips"][0]["notes"], json!([]));
}
