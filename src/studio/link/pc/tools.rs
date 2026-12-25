//! Phone-only tools. Audio work runs on a worker. The host lock is never
//! held while rendering, fetching the speech model or transcribing.
use super::*;
use crate::{
    edit::{rack_rows, rack_step, set_rack_step},
    model::{Project, Track},
    producer::attachments,
    providers::{
        Provider,
        ledger::{Ledger, Spent},
    },
    speech::{self, Spoken, Stage},
};

pub(super) const FEATURES: &[&str] = &[
    "voice.1",
    "lyrics.1",
    "chords.1",
    "reading.1",
    "inserts.1",
    "usage.1",
    "rack.1",
    "takes.1",
    "undo.1",
    "songs.1",
    "queue.1",
    "master.1",
    "together.1",
];

fn pcm(data: &Value, seconds: u32) -> Result<Vec<u8>> {
    let encoded = data.as_str().context("Missing recording")?;
    ensure!(encoded.len() <= 6_000_000, "Recording too large.");
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    let reader = hound::WavReader::new(bytes.as_slice()).context("Expected a WAV recording.")?;
    let spec = reader.spec();
    ensure!(
        spec.channels == 1
            && spec.sample_rate == 24_000
            && spec.bits_per_sample == 16
            && spec.sample_format == hound::SampleFormat::Int
            && (1..=seconds * 24_000).contains(&reader.duration())
            && bytes.len() <= seconds as usize * 48_000 + 65536,
        "Record a shorter mono WAV at 24 kHz."
    );
    Ok(bytes)
}

pub(super) fn attachment(cmd: &mut Value) -> Result<Option<attachments::File>> {
    if cmd["recording"].is_null() {
        return Ok(None);
    }
    let bytes = pcm(&cmd["recording"].take(), 30)?;
    Ok(Some(attachments::File::new("Recording.wav".into(), bytes)?))
}

enum Input {
    Mic(Vec<u8>),
    Vocal {
        id: String,
        revision: String,
        track: usize,
    },
}
pub(super) struct Lyrics {
    id: String,
    revision: String,
    from: f32,
    words: Vec<Spoken>,
}
impl Lyrics {
    pub(super) fn write(&self, id: &str, revision: &Value, p: &mut Project) -> Result<()> {
        ensure!(
            self.id == id && revision == &self.revision,
            "The song changed. Transcribe again."
        );
        crate::edit::lyrics::heard(p, &self.words, f64::from(self.from))?;
        p.validate()
    }
}
struct Job {
    id: String,
    peer: EndpointId,
    checked: Instant,
    status: Value,
    lyrics: Option<Arc<Lyrics>>,
    running: bool,
    cancelled: bool,
}
impl Job {
    fn live(&self) -> bool {
        !self.cancelled && self.checked.elapsed() < Duration::from_secs(60)
    }
}
#[derive(Default, Clone)]
pub(super) struct Jobs(Arc<Mutex<Option<Job>>>);
impl Jobs {
    pub(super) fn rest(&self) {
        let mut slot = self.0.lock().unwrap();
        if slot.as_ref().is_some_and(|job| !job.running && !job.live()) {
            *slot = None;
        }
    }
    fn find<'a>(slot: &'a mut Option<Job>, peer: EndpointId, id: &Value) -> Result<&'a mut Job> {
        slot.as_mut()
            .filter(|j| j.peer == peer && id == &j.id && j.live())
            .context("Transcription expired. Try again.")
    }
    pub(super) fn lyrics(&self, peer: EndpointId, cmd: &Value) -> Result<Option<Arc<Lyrics>>> {
        if cmd["edit"]["kind"] != "heard" {
            return Ok(None);
        }
        let mut slot = self.0.lock().unwrap();
        let job = Self::find(&mut slot, peer, &cmd["edit"]["job"])?;
        Ok(Some(
            job.lyrics.clone().context("Transcription is not ready.")?,
        ))
    }
    pub(super) fn request(
        &self,
        host: &Arc<Mutex<Host>>,
        peer: EndpointId,
        library: library::Library,
        cmd: &Value,
    ) -> Result<Value> {
        if cmd["type"] != "speech.start" {
            let mut slot = self.0.lock().unwrap();
            let job = Self::find(&mut slot, peer, &cmd["job"])?;
            if cmd["type"] == "speech.cancel" {
                job.cancelled = true;
                if !job.running {
                    *slot = None;
                }
                return Ok(json!({"type":"result"}));
            }
            job.checked = Instant::now();
            return Ok(job.status.clone());
        }
        let input = if cmd["recording"].is_null() {
            let id = cmd["id"].as_str().context("Missing song")?;
            let revision = cmd["revision"].as_str().context("Missing revision")?;
            ensure!(id.len() <= 128 && revision.len() <= 128, "Invalid song.");
            Input::Vocal {
                id: id.into(),
                revision: revision.into(),
                track: serde_json::from_value(cmd["track"].clone())?,
            }
        } else {
            Input::Mic(pcm(&cmd["recording"], 90)?)
        };
        let id = B64.encode(random::<16>()?);
        let mut slot = self.0.lock().unwrap();
        ensure!(
            !slot
                .as_ref()
                .is_some_and(|j| j.running || j.live() && j.peer != peer),
            "Another transcription is in progress."
        );
        *slot = Some(Job {
            id: id.clone(),
            peer,
            checked: Instant::now(),
            status: json!({"type":"result","stage":"preparing"}),
            lyrics: None,
            running: true,
            cancelled: false,
        });
        let jobs = self.clone();
        let host = Arc::downgrade(host);
        if let Err(e) = thread::Builder::new()
            .name("Phone transcription".into())
            .spawn(move || {
                let cancel = || {
                    if !jobs.0.lock().unwrap().as_ref().is_some_and(Job::live) {
                        return true;
                    }
                    !host
                        .upgrade()
                        .is_some_and(|h| h.lock().unwrap().device.trusted.contains(&peer))
                };
                let tell = |stage| {
                    let (stage, progress) = match stage {
                        Stage::Downloading(x) => ("downloading", x),
                        Stage::Listening(x) => ("listening", x),
                    };
                    if let Some(j) = jobs.0.lock().unwrap().as_mut() {
                        j.status = json!({"type":"result","stage":stage,"progress":progress});
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    transcribe(&library, input, &cancel, &tell)
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Transcription failed.")));
                let cancelled = cancel();
                let mut slot = jobs.0.lock().unwrap();
                if cancelled || !slot.as_ref().is_some_and(Job::live) {
                    *slot = None;
                    return;
                }
                if let Some(job) = slot.as_mut() {
                    job.running = false;
                    match result {
                        Ok((text, lyrics)) => {
                            job.status = json!({"type":"result","stage":"done","text":text});
                            job.lyrics = lyrics.map(Arc::new);
                        }
                        Err(e) => job.status = json!({"type":"error","message":e.to_string()}),
                    }
                }
            })
        {
            *slot = None;
            return Err(e.into());
        }
        Ok(json!({"type":"result","job":id}))
    }
}

fn transcribe(
    library: &library::Library,
    input: Input,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<(String, Option<Lyrics>)> {
    ensure!(!cancel(), "Cancelled");
    let (frames, rate, source) = match input {
        Input::Mic(bytes) => {
            let mut wav = hound::WavReader::new(bytes.as_slice())?;
            let frames = wav
                .samples::<i16>()
                .map(|n| n.map(|x| [f32::from(x) / 32768.; 2]))
                .collect::<hound::Result<Vec<_>>>()?;
            (frames, 24_000, None)
        }
        Input::Vocal {
            id,
            revision,
            track,
        } => {
            let (head, mut p) = library.load(&id)?;
            ensure!(
                head["revision"] == revision,
                "The song changed. Refresh before transcribing."
            );
            let t = p.tracks.get(track).context("Missing vocal track")?;
            let mut dry = Track::new(&t.name, t.sound);
            dry.id = t.id;
            let (mut a, mut b) = (f32::MAX, 0_f32);
            for clip in t.clips.iter().filter(|c| c.sample.is_some()) {
                let mut c = clip.clone();
                c.muted = false;
                a = a.min(c.start);
                b = b.max(c.end());
                dry.clips.push(c);
            }
            ensure!(a < b, "Choose a track with a vocal recording.");
            let clock = p.clock();
            ensure!(
                clock.seconds(b.into()) - clock.seconds(a.into()) <= 600.,
                "Choose a vocal up to 10 minutes."
            );
            for t in &mut p.tracks {
                t.clips.clear();
            }
            p.tracks[track] = dry;
            let frames = crate::audio::render_range(&p, a, b, Some(&[track]), false, cancel)?;
            (frames, 48_000, Some((id, revision, a)))
        }
    };
    ensure!(!cancel(), "Cancelled");
    let recognize = if source.is_some() {
        speech::sung_words
    } else {
        speech::words
    };
    let words = recognize(&frames, rate, cancel, tell)
        .context("Could not transcribe. Check the speech model on your computer and try again.")?;
    ensure!(!words.is_empty(), "No clear words detected.");
    ensure!(words.len() <= 10_000, "Too many words in this take.");
    if let Some((id, revision, from)) = source {
        Ok((
            String::new(),
            Some(Lyrics {
                id,
                revision,
                from,
                words,
            }),
        ))
    } else {
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        ensure!(text.len() <= 32_000, "Dictate a shorter message.");
        Ok((text, None))
    }
}

pub(super) fn usage(ledger: &Ledger) -> Result<Value> {
    let today = crate::clock::today().context("Set the computer clock to see usage.")?;
    let mut spans = vec![];
    for days in [7, 30, 0] {
        let usage = ledger.rows((days > 0).then(|| today - time::Duration::days(days - 1)));
        let mut rows = vec![];
        for provider in Provider::ALL {
            let mut s = Spent::default();
            for r in usage.iter().filter(|r| r.provider == provider) {
                s.add(r.spent);
            }
            if s.turns > 0 || s.tokens() > 0 {
                rows.push(json!({"provider":format!("{provider:?}"),"turns":s.turns,"input":s.input,"cached":s.cached,"output":s.output,"seconds":s.seconds}));
            }
        }
        spans.push(json!({"days":days,"rows":rows}));
    }
    Ok(json!({"type":"result","spans":spans}))
}

pub(super) fn effects(t: &Track) -> Vec<Value> {
    let mut effects = vec![];
    for (name, amount) in [
        ("Drive", Some(t.drive)),
        ("Delay", Some(t.delay)),
        ("Space", Some(t.space)),
        ("Compressor", t.fx.compressor.as_ref().map(|c| c.mix)),
    ] {
        if let Some(amount) = amount {
            if t.frozen.is_some() {
                effects.push(json!({"name":name,"bypass":amount==0.}));
            } else {
                effects.push(json!({"name":name,"amount":amount}));
            }
        }
    }
    for (name, on) in [
        ("High pass", t.fx.high_pass.is_some()),
        ("EQ", !t.fx.eq.is_empty()),
        ("Gate", t.fx.gate.is_some()),
        ("Limiter", t.fx.limiter_db.is_some()),
        ("Stereo width", t.fx.width != 1.),
    ] {
        if on {
            effects.push(json!({"name":name}));
        }
    }
    for slot in t.inserts.iter().take(64) {
        effects.push(
            json!({"name":slot.name.chars().take(120).collect::<String>(),"bypass":slot.bypass}),
        );
    }
    effects
}
pub(super) fn insert(t: &mut Track, slot: usize, amount: f32) -> Result<()> {
    ensure!(
        t.frozen.is_none(),
        "Unfreeze this track on the computer first."
    );
    ensure!(
        (0.0..=1.).contains(&amount),
        "Effect amount must be between 0 and 100%."
    );
    let value = match slot {
        0 => &mut t.drive,
        1 => &mut t.delay,
        2 => &mut t.space,
        3 => &mut t.fx.compressor.as_mut().context("Missing compressor")?.mix,
        _ => bail!("Edit this insert on the computer."),
    };
    *value = amount;
    Ok(())
}
const STEP: f32 = 0.25;
fn bounds(p: &Project, bar: u32) -> Result<(u32, f32, usize)> {
    let last = p.meter.bar_before(p.beats()).max(1);
    ensure!((1..=last).contains(&bar), "Choose a bar inside this song.");
    let start = p.meter.bar_start(bar);
    let count = ((p.meter.bar_end(bar) - start) / STEP).round() as usize;
    ensure!((1..=512).contains(&count), "Invalid step count.");
    Ok((last, start, count))
}
pub(super) fn rack(p: &Project, bar: u32) -> Result<Value> {
    let (last, start, count) = bounds(p, bar)?;
    let rows = rack_rows(p, |_| None);
    ensure!(
        rows.len() <= 512 && rows.len() * count <= 32768,
        "Too many steps to show on the phone."
    );
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|r| p.tracks[r.track].frozen.is_none())
        .map(|r| {
            let hits: Vec<_> = (0..count)
                .map(|i| {
                    rack_step(&p.tracks[r.track], r.pitch, start + i as f32 * STEP, STEP).is_some()
                })
                .collect();
            json!({"track":r.track,"pitch":r.pitch,"name":r.name,"hits":hits})
        })
        .collect();
    Ok(json!({"type":"result","last":last,"rows":rows}))
}
pub(super) fn toggle(
    p: &mut Project,
    bar: u32,
    track: usize,
    pitch: u8,
    mut steps: Vec<usize>,
) -> Result<()> {
    let (_, start, count) = bounds(p, bar)?;
    ensure!(
        !steps.is_empty() && steps.len() <= count && steps.iter().all(|i| *i < count),
        "Invalid rack steps."
    );
    steps.sort_unstable();
    ensure!(steps.windows(2).all(|w| w[0] != w[1]), "Repeated step.");
    ensure!(
        p.tracks.get(track).is_some_and(|t| t.frozen.is_none())
            && rack_rows(p, |_| None)
                .iter()
                .any(|r| r.track == track && r.pitch == pitch),
        "Choose an available rack row."
    );
    for i in steps {
        let beat = start + i as f32 * STEP;
        let on = rack_step(&p.tracks[track], pitch, beat, STEP).is_some();
        set_rack_step(p, (track, pitch), beat, STEP, (!on).then_some(0.8))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sound;

    #[test]
    fn phone_jobs_are_private_and_expire() {
        let peer = SecretKey::from_bytes(&[1; 32]).public();
        let other = SecretKey::from_bytes(&[2; 32]).public();
        let mut slot = Some(Job {
            id: "take".into(),
            peer,
            checked: Instant::now(),
            status: Value::Null,
            lyrics: None,
            running: true,
            cancelled: false,
        });
        assert!(Jobs::find(&mut slot, other, &json!("take")).is_err());
        assert!(Jobs::find(&mut slot, peer, &json!("other")).is_err());
        Jobs::find(&mut slot, peer, &json!("take"))
            .unwrap()
            .cancelled = true;
        assert!(Jobs::find(&mut slot, peer, &json!("take")).is_err());
        let job = slot.as_mut().unwrap();
        job.cancelled = false;
        job.checked -= Duration::from_secs(61);
        assert!(Jobs::find(&mut slot, peer, &json!("take")).is_err());
    }

    #[test]
    fn phone_recording_limits() -> Result<()> {
        let wav = attachments::mono_wav(&vec![[0.2; 2]; 2400], 24000, 24000)?;
        let data = json!(base64::engine::general_purpose::STANDARD.encode(&wav));
        assert_eq!(pcm(&data, 1)?, wav);
        let mut msg = json!({"recording":data});
        assert_eq!(attachment(&mut msg)?.unwrap().name, "Recording.wav");
        assert!(msg["recording"].is_null());
        assert!(pcm(&data, 0).is_err());
        assert!(pcm(&json!("garbage"), 90).is_err());
        Ok(())
    }

    #[test]
    fn phone_rack_and_inserts() -> Result<()> {
        let mut p = Project::default();
        p.tracks.push(Track::new("Kit", Sound::Drums));
        let row = rack(&p, 1)?["rows"][0].clone();
        let pitch = row["pitch"].as_u64().unwrap() as u8;
        assert!(toggle(&mut p, 1, 0, pitch, vec![0, 0]).is_err());
        assert!(toggle(&mut p, 1, 0, pitch, vec![512]).is_err());
        toggle(&mut p, 1, 0, pitch, vec![0, 4])?;
        assert_eq!(rack(&p, 1)?["rows"][0]["hits"][4], true);
        toggle(&mut p, 1, 0, pitch, vec![4])?;
        assert_eq!(rack(&p, 1)?["rows"][0]["hits"][4], false);
        let t = &mut p.tracks[0];
        assert!(insert(t, 2, 1.5).is_err());
        assert!(insert(t, 7, 0.2).is_err());
        insert(t, 1, 0.5)?;
        assert_eq!(effects(t)[1]["amount"], 0.5);
        insert(t, 1, 0.)?;
        assert_eq!(t.delay, 0.);
        Ok(())
    }

    #[test]
    fn phone_lyrics_require_same_revision_and_empty_bars() -> Result<()> {
        let mut p = Project::default();
        let lyrics = Lyrics {
            id: "song".into(),
            revision: "one".into(),
            from: 0.,
            words: vec![Spoken {
                text: "Moonlight".into(),
                start: 0.,
                end: 0.7,
            }],
        };
        assert!(lyrics.write("song", &json!("two"), &mut p).is_err());
        lyrics.write("song", &json!("one"), &mut p)?;
        let original = p.clone();
        assert!(lyrics.write("song", &json!("one"), &mut p).is_err());
        assert_eq!(p, original);
        Ok(())
    }

    #[test]
    fn phone_usage_excludes_model_and_account() -> Result<()> {
        let mut ledger = Ledger::default();
        ledger.add(
            crate::clock::today().unwrap(),
            crate::providers::ledger::Row {
                provider: Provider::Claude,
                model: "private".into(),
                spent: Spent {
                    turns: 2,
                    input: 5,
                    ..Default::default()
                },
            },
        );
        let result = usage(&ledger)?;
        assert_eq!(result["spans"][0]["rows"][0]["turns"], 2);
        assert!(!result.to_string().contains("private"));
        Ok(())
    }
}
