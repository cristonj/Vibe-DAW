use super::*;
use crate::work::{Part, Progress};
#[allow(dead_code)]
pub fn render_range(
    p: &Project,
    from: f32,
    to: f32,
    solo: Option<&[usize]>,
    master: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<[f32; 2]>> {
    ensure!(
        from >= 0. && to > from && to.is_finite(),
        "Invalid render range"
    );
    let mut song = p.clone();
    if let Some(ids) = solo {
        ensure!(
            ids.iter().all(|&i| i < song.tracks.len()),
            "Missing solo track"
        );
        let empty = ids.iter().all(|&i| song.tracks[i].disabled);
        for (i, t) in song.tracks.iter_mut().enumerate() {
            t.disabled |= empty;
            t.solo = ids.contains(&i);
            if t.solo {
                t.mute = false;
            }
        }
    }
    let mut r = Renderer::new(&song, EXPORT_RATE, false);
    r.dry = !master;
    r.seek(from);
    r.end = (r.clock.seconds(to as f64) * r.rate).round() as u64;
    collect(r, cancel)
}
#[allow(dead_code)]
pub fn render_track(p: &Project, track: usize, cancel: &dyn Fn() -> bool) -> Result<Vec<[f32; 2]>> {
    let mut t = p.tracks.get(track).context("Missing track")?.clone();
    t.routing = Routing::default();
    t.mute = false;
    t.solo = false;
    let mut song = p.clone();
    song.master_fx = ChannelFx::default();
    song.tracks = vec![t];
    let mut r = Renderer::new(&song, EXPORT_RATE, false);
    r.dry = true;
    r.tracks[0].1.pre_fader = true;
    r.end = r
        .end
        .max(r.tracks[0].1.events.last().map_or(0, |e| e.through));
    collect(r, cancel)
}
fn collect(mut r: Renderer, cancel: &dyn Fn() -> bool) -> Result<Vec<Frame>> {
    r.check_plugins()?;
    let mut frames = Vec::new();
    while r.position < r.end {
        if frames.len().is_multiple_of(4096) {
            ensure!(!cancel(), "Render cancelled");
            frames.try_reserve(4096)?;
        }
        if let Some(x) = r.next_offline() {
            frames.push(x)
        } else {
            break;
        }
    }
    r.check_plugins()?;
    Ok(frames)
}

pub const EXPORT_RATE: u32 = 48_000;
const PREVIEW_RATE: u32 = 24_000;
const MAX_PREVIEW_SECONDS: f32 = 12.;

pub(super) fn wav<W: Write + Seek>(
    out: W,
    p: &Project,
    sr: u32,
    beat: f32,
    max: u64,
    mono: bool,
) -> Result<()> {
    let pcm = Pcm {
        rate: sr,
        mono,
        bits: 16,
    };
    write_pcm(out, p, pcm, beat, max, Progress::default().whole())
}
/// How a mix is written: samples per second, channels and bits per sample.
#[derive(Clone, Copy)]
pub(super) struct Pcm {
    pub rate: u32,
    pub mono: bool,
    pub bits: u16,
}
pub(super) fn write_pcm<W: Write + Seek>(
    out: W,
    p: &Project,
    Pcm {
        rate: sr,
        mono,
        bits,
    }: Pcm,
    beat: f32,
    max: u64,
    progress: Part,
) -> Result<()> {
    let mut engine = Renderer::new(p, sr, false);
    engine.check_plugins()?;
    engine.seek(beat);
    ensure!(
        engine.position < engine.end,
        "Place the playhead inside the song"
    );
    let start = engine.position;
    let frames = max.min(engine.end + live::tail(p, sr) - start).max(1);
    let mut w = hound::WavWriter::new(
        out,
        hound::WavSpec {
            channels: if mono { 1 } else { 2 },
            sample_rate: sr,
            bits_per_sample: bits,
            sample_format: if bits == 32 {
                hound::SampleFormat::Float
            } else {
                hound::SampleFormat::Int
            },
        },
    )?;
    for n in 0..max {
        if n % 4096 == 0 {
            progress.step(n as f64 / frames as f64)?;
        }
        let Some([left, right]) = engine.next_offline() else {
            break;
        };
        let frame = if mono {
            [(left + right) * 0.5, 0.]
        } else {
            [left, right]
        };
        for &value in &frame[..if mono { 1 } else { 2 }] {
            match bits {
                32 => w.write_sample(value)?,
                24 => w.write_sample((value.clamp(-1., 1.) * 8388607.).round() as i32)?,
                _ => w.write_sample((value * 32767.).round() as i16)?,
            }
        }
    }
    engine.check_plugins()?;
    w.finalize()?;
    progress.step(1.)
}
#[derive(Default, Clone, Copy)]
pub struct Stems {
    pub master: bool,
    pub normalize: bool,
    pub tail: f32,
}
impl Stems {
    fn write_stem<W: Write + Seek>(&self, out: W, song: &Project, progress: Part) -> Result<()> {
        let mut writer = hound::WavWriter::new(
            out,
            hound::WavSpec {
                channels: 2,
                sample_rate: EXPORT_RATE,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )?;
        let mut engine = Renderer::new(song, EXPORT_RATE, false);
        engine.dry = !self.master;
        engine.end = (engine.clock.seconds(song.beats() as f64) * engine.rate).round() as u64
            + (self.tail.clamp(0., 10.) * EXPORT_RATE as f32).round() as u64;
        engine.check_plugins()?;
        // Measure and write exactly the same performance, even with an
        // instrument that varies between passes. Spill long takes to disk.
        let mut spool = self
            .normalize
            .then(|| std::io::BufWriter::new(tempfile::spooled_tempfile(32 << 20)));
        let mut peak = 0f32;
        while let Some(frame) = engine.next_offline() {
            if engine.position % 1024 == 1 {
                let frac = engine.position as f64 / engine.end as f64;
                progress.step(if self.normalize { frac * 0.9 } else { frac })?;
            }
            if let Some(raw) = &mut spool {
                for v in frame {
                    peak = peak.max(v.abs());
                    raw.write_all(&v.to_ne_bytes())?;
                }
            } else {
                for v in frame {
                    writer.write_sample(v)?;
                }
            }
        }
        engine.check_plugins()?;
        if let Some(mut raw) = spool {
            use std::io::Read;
            raw.flush()?;
            let mut raw = raw.into_inner().map_err(|e| e.into_error())?;
            raw.rewind()?;
            let mut reader = std::io::BufReader::new(raw);
            for i in 0..engine.position {
                if i % 4096 == 0 {
                    progress.step(0.9 + 0.1 * i as f64 / engine.position as f64)?;
                }
                for _ in 0..2 {
                    let mut bytes = [0; 4];
                    reader.read_exact(&mut bytes)?;
                    let v = f32::from_ne_bytes(bytes);
                    writer.write_sample(if peak > 0. { v / peak } else { v })?;
                }
            }
        }
        writer.finalize()?;
        Ok(())
    }

    /// Solo each populated track in turn, retaining its bus routing.
    pub(crate) fn export(&self, p: &Project, folder: &Path, progress: &Progress) -> Result<String> {
        let mut song = p.clone();
        let total = p.tracks.iter().filter(|t| !t.clips.is_empty()).count();
        ensure!(total > 0, "No clips to export");
        for (number, (i, t)) in p
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.clips.is_empty())
            .enumerate()
        {
            for (j, ch) in song.tracks.iter_mut().enumerate() {
                ch.solo = i == j;
                ch.mute = i != j && !ch.bus;
                // Disabled channels require no score or plug-in preparation.
                ch.disabled = p.tracks[j].disabled || ch.mute;
            }
            let name = files::file_name(&t.name);
            let path = folder.join(format!("{:02} {name}.wav", i + 1));
            files::atomic(&path, |f| {
                let step = |n: usize| n as f64 / total as f64;
                let part = progress.part(step(number), step(number + 1));
                self.write_stem(std::io::BufWriter::new(f), &song, part)
            })?;
        }
        Ok(format!("Exported {total} stems to {}", folder.display()))
    }
}
#[cfg(test)]
pub fn export(p: &Project, path: &Path) -> Result<()> {
    files::atomic(path, |f| {
        wav(
            std::io::BufWriter::new(f),
            p,
            EXPORT_RATE,
            0.,
            u64::MAX,
            false,
        )
    })
}
pub fn preview_seconds(p: &Project, beat: f32) -> f32 {
    (p.clock().span(beat as f64, p.beats() as f64) as f32).clamp(0., MAX_PREVIEW_SECONDS)
}
/// Encode a bounded mono WAV starting at the playhead.
pub fn preview(p: &Project, beat: f32) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(vec![]);
    let frames = (preview_seconds(p, beat) * PREVIEW_RATE as f32).floor() as u64;
    ensure!(
        frames > 0,
        "Move the playhead inside the arrangement to attach audio"
    );
    wav(&mut bytes, p, PREVIEW_RATE, beat, frames, true)?;
    Ok(bytes.into_inner())
}

#[test]
fn routing_and_stems() {
    let mut p = Project::default();
    let mut t = Track::new("Tone", Sound::Keys);
    let mut c = Clip::new("A", 0., 1.);
    c.notes.push(Note::new(60, 0., 0.5, 1.));
    t.clips.push(c);
    p.tracks.push(t.clone());
    let mut old = serde_json::to_value(&p).unwrap();
    let row = old["tracks"][0].as_object_mut().unwrap();
    row.remove("routing");
    row.remove("bus");
    assert_eq!(serde_json::from_value::<Project>(old).unwrap(), p);
    let mut bus = Track::new("Bus", Sound::Audio);
    bus.bus = true;
    t.routing.output = Some(0);
    p.tracks = vec![bus, t.clone(), t];
    assert_eq!(p.order().unwrap(), [1, 2, 0]);
    p.tracks[1].routing.duck = Some(0);
    assert!(p.order().is_none());
    p.tracks[1].routing.duck = None;
    let mut env = 0.;
    assert!(duck(&mut env, 1., 0.9, 0.8) < 0.3);
    assert!(duck(&mut env, 0., 0.9, 0.8) < 1.);
    let dir = tempfile::tempdir().unwrap();
    Stems {
        tail: 0.5,
        ..Default::default()
    }
    .export(&p, dir.path(), &Progress::default())
    .unwrap();
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
    for entry in dir.path().read_dir().unwrap() {
        let w = hound::WavReader::open(entry.unwrap().path()).unwrap();
        assert_eq!(
            w.duration(),
            (p.beats() as f64 * 48000. * 60. / p.bpm as f64).round() as u32 + 24000
        );
    }
}

#[test]
fn normalized_stem_is_the_original_divided_by_its_peak() -> Result<()> {
    let mut p = Project::default();
    let mut track = Track::new("piano", Sound::Keys);
    let mut c = Clip::new("chord", 0., 1.);
    c.add(60, 0., 0.5, 0.7);
    track.clips.push(c);
    p.tracks.push(track);
    let render = |normalize| -> Result<Vec<f32>> {
        let mut data = Cursor::new(Vec::new());
        Stems {
            normalize,
            ..Default::default()
        }
        .write_stem(&mut data, &p, Progress::default().whole())?;
        data.rewind()?;
        Ok(hound::WavReader::new(data)?
            .into_samples::<f32>()
            .collect::<std::result::Result<_, _>>()?)
    };
    let original = render(false)?;
    let peak = original.iter().map(|v| v.abs()).fold(0f32, f32::max);
    assert!(peak > 0.);
    assert!(
        render(true)?
            .into_iter()
            .eq(original.iter().map(|v| v / peak))
    );
    Ok(())
}
