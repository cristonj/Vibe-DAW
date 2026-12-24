//! Recordings made on a phone, put where they were sung.
use super::*;
use crate::{
    files::{self, Sample},
    model::{Clip, MAX_BEATS, Project, Sound, Track},
};

/// About forty minutes at the phone's recording quality.
const MAX_TAKE: usize = 40_000_000;
/// What Apple's AAC encoder puts in front of a recording that does not say.
const APPLE_PRIMING: f64 = 2112.;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Take {
    name: String,
    /// Base64 of the file as the phone recorded it.
    audio: String,
    /// Where the first sample belongs. Below zero when recording ran before bar 1.
    start_beat: f64,
    /// An audio track with room there, or a new track.
    track: Option<usize>,
}

/// Boxes inside an MP4, as their type and contents.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let kind = data.get(4..8)?;
        let (from, size) = match size {
            0 => (8, data.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(data.get(8..16)?.try_into().ok()?)).ok()?,
            ),
            n => (8, n),
        };
        let body = data.get(from..size)?;
        data = &data[size..];
        Some((kind, body))
    })
}
fn inside<'a>(data: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    boxes(data).find(|b| b.0 == kind).map(|b| b.1)
}
fn number(data: &[u8], at: usize, wide: bool) -> Option<i64> {
    Some(if wide {
        i64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?)
    } else {
        i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?).into()
    })
}
/// Seconds of silence the encoder added before the first recorded sample.
/// Decoding keeps them, which would put every take 48 ms late.
fn priming(file: &[u8], rate: u32) -> f64 {
    let Some(movie) = inside(file, b"moov") else {
        return 0.;
    };
    let listed = || {
        let track = boxes(movie).filter(|b| b.0 == b"trak").find(|b| {
            inside(b.1, b"mdia")
                .is_some_and(|m| inside(m, b"minf").is_some_and(|m| inside(m, b"smhd").is_some()))
        })?;
        let header = inside(inside(track.1, b"mdia")?, b"mdhd")?;
        let scale = number(header, if *header.first()? == 1 { 20 } else { 12 }, false)?;
        let edits = inside(inside(track.1, b"edts")?, b"elst")?;
        let wide = *edits.first()? == 1;
        let (step, media) = if wide { (20, 8) } else { (12, 4) };
        let count = usize::try_from(number(edits, 4, false)?).ok()?;
        // An empty edit says -1. The audio starts at the next one.
        let at = (0..count.min(16))
            .filter_map(|i| number(edits, 8 + i * step + media, wide))
            .find(|t| *t >= 0)?;
        (scale > 0).then(|| at as f64 / scale as f64)
    };
    listed()
        .unwrap_or(APPLE_PRIMING / f64::from(rate))
        .clamp(0., 0.5)
}

impl Take {
    pub(super) fn add(self, p: &mut Project) -> Result<()> {
        ensure!(
            self.audio.len() <= MAX_TAKE,
            "This take is too long to send. Share it to the computer instead."
        );
        ensure!(self.start_beat.is_finite(), "Invalid take position");
        let bytes = base64::engine::general_purpose::STANDARD.decode(self.audio)?;
        let room = files::MAX_FRAMES.saturating_sub(files::used_audio(p).0);
        let skip_file = bytes.clone();
        let sample = Sample::decode(bytes, room)?;
        files::check_audio_room(p, sample.frames.len(), sample.encoded_len())?;
        let clock = p.clock();
        // Before bar 1 there is no timeline, so the clip starts further in.
        let early = (-clock.seconds(self.start_beat)).max(0.);
        let start = self.start_beat.max(0.) as f32;
        let offset = priming(&skip_file, sample.rate) + early;
        let seconds = f64::from(sample.seconds()) - offset;
        ensure!(seconds > 0.02, "This take ends before the song starts.");
        ensure!(
            start < MAX_BEATS,
            "This take starts after the end of the song."
        );
        let name = match self.name.trim() {
            "" => "Phone take",
            name => name,
        };
        let length = (clock.beat(clock.seconds(start.into()) + seconds) as f32 - start)
            .max(0.01)
            .min(MAX_BEATS - start);
        let mut clip = Clip::new(name, start, length);
        clip.offset = offset as f32;
        clip.sample = Some(files::push_or_reuse(p, sample));
        let track = match self.track {
            Some(i) => {
                let t = p.tracks.get(i).context("Missing track")?;
                ensure!(
                    t.sound == Sound::Audio && t.frozen.is_none() && t.fits(start, length, None),
                    "{} already has something there. Choose another track.",
                    t.name
                );
                i
            }
            None => {
                p.tracks.push(Track::new(name, Sound::Audio));
                p.tracks.len() - 1
            }
        };
        p.tracks[track].clips.push(clip);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(seconds: f32) -> String {
        let frames = vec![[0.2; 2]; (48_000. * seconds) as usize];
        let sample = Sample::from_frames(frames, 48_000).unwrap();
        base64::engine::general_purpose::STANDARD.encode(sample.source_bytes())
    }
    fn take(start_beat: f64, track: Option<usize>) -> Take {
        Take {
            name: " Verse ".into(),
            audio: wav(2.),
            start_beat,
            track,
        }
    }

    #[test]
    fn a_take_lands_where_it_was_sung() -> Result<()> {
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        take(4., None).add(&mut p)?;
        let (t, c) = (&p.tracks[0], &p.tracks[0].clips[0]);
        assert_eq!((t.name.as_str(), t.sound), ("Verse", Sound::Audio));
        assert_eq!((c.start, c.offset), (4., 0.));
        assert!((c.length - 4.).abs() < 0.01, "{}", c.length);
        // No room on that track, and the song stays as it was.
        let before = p.clone();
        assert!(take(6., Some(0)).add(&mut p).is_err());
        assert_eq!(p.tracks, before.tracks);
        take(8., Some(0)).add(&mut p)?;
        assert_eq!((p.tracks.len(), p.tracks[0].clips.len()), (1, 2));
        // The count before bar 1 is skipped, not squeezed in.
        take(-1., None).add(&mut p)?;
        let c = &p.tracks[1].clips[0];
        assert_eq!(c.start, 0.);
        assert!((c.offset - 0.5).abs() < 1e-3 && (c.length - 3.).abs() < 0.01);
        assert!(take(-5., None).add(&mut p).is_err());
        p.validate()
    }

    fn atom(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let size = (8 + body.len()) as u32;
        [&size.to_be_bytes(), kind, body].concat()
    }
    #[test]
    fn encoder_silence_is_skipped() {
        let words = |n: &[i32]| n.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<_>>();
        let file = |edits: Option<Vec<u8>>| {
            let sound = atom(b"minf", &atom(b"smhd", &[0; 8]));
            let media = [atom(b"mdhd", &words(&[0, 0, 0, 44_100, 0, 0])), sound].concat();
            let mut track = atom(b"mdia", &media);
            if let Some(edits) = edits {
                track.extend(atom(b"edts", &atom(b"elst", &edits)));
            }
            let movie = atom(b"moov", &atom(b"trak", &track));
            [atom(b"ftyp", b"M4A "), movie].concat()
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        near(priming(&file(None), 44_100), 2112. / 44_100.);
        let listed = words(&[0, 1, 1000, 1024, 0x10000]);
        near(priming(&file(Some(listed)), 44_100), 1024. / 44_100.);
        // An empty edit comes first.
        let late = words(&[0, 2, 10, -1, 0x10000, 1000, 2112, 0x10000]);
        near(priming(&file(Some(late)), 44_100), 2112. / 44_100.);
        near(priming(b"RIFF1234WAVEfmt ", 44_100), 0.);
        near(priming(&file(None)[..30], 44_100), 0.);
    }

    /// A click half a second into an AAC file.
    #[test]
    fn a_compressed_take_starts_on_time() -> Result<()> {
        let file = include_bytes!("fixtures/click.m4a");
        let mut p = Project::default();
        Take {
            name: String::new(),
            audio: base64::engine::general_purpose::STANDARD.encode(file),
            start_beat: 0.,
            track: None,
        }
        .add(&mut p)?;
        let (sample, clip) = (&p.samples[0], &p.tracks[0].clips[0]);
        let hit = sample.frames.iter().position(|f| f[0].abs() > 0.2).unwrap();
        let heard = hit as f32 / sample.rate as f32 - clip.offset;
        assert!((heard - 0.5).abs() < 0.001, "{heard}");
        assert_eq!(clip.name, "Phone take");
        Ok(())
    }
}
