//! Render a sample performance on the provider worker. Playback and export
//! see an ordinary embedded stereo recording, with no live sampler to run.
use crate::files::Sample;
use anyhow::{Result, ensure};
use std::{f64::consts::PI, io::Cursor, sync::Arc};

const RATE: usize = 48_000;
const MAX_LENGTH: usize = 60 * RATE;
// Bound work even if every hit overlaps or consumes a high-rate recording.
const MAX_WORK: usize = 4 * MAX_LENGTH;

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hit {
    pub start: f32,
    pub duration: f32,
    #[serde(default)]
    pub semitones: f32,
    #[serde(default = "normal_velocity")]
    pub velocity: f32,
    #[serde(default)]
    pub offset: f32,
    #[serde(default)]
    pub reverse: bool,
}

fn normal_velocity() -> f32 {
    0.8
}

// Each row is a fractional delay of the same Blackman-windowed low-pass.
// Stretch the kernel when pitching up so the cutoff follows output Nyquist.
// Interpolating adjacent rows avoids quantizing pitch to the phase grid.
const PHASES: usize = 128;
const RADIUS: usize = 24;

struct Filter {
    radius: usize,
    rows: Vec<f32>,
}

impl Filter {
    fn new(scale: f64) -> Self {
        let radius = (RADIUS as f64 * scale).ceil() as usize;
        let mut rows = vec![0.; (PHASES + 1) * 2 * radius];
        for (phase, row) in rows.chunks_exact_mut(2 * radius).enumerate() {
            let center = (radius - 1) as f64 + phase as f64 / PHASES as f64;
            for (i, weight) in row.iter_mut().enumerate() {
                let x = PI * (i as f64 - center);
                let c = (x / radius as f64).cos();
                let window = 0.34 + c * (0.5 + 0.16 * c);
                let y = 0.91 * x / scale;
                let sinc = if y == 0. { 1. } else { y.sin() / y };
                *weight = (sinc * window) as f32;
            }
            let sum = row.iter().sum::<f32>();
            for weight in row {
                *weight /= sum;
            }
        }
        Self { radius, rows }
    }

    fn frame(&self, source: &[[f32; 2]], position: f64) -> [f32; 2] {
        let phase = position.fract() * PHASES as f64;
        let alpha = phase.fract() as f32;
        let tap = position as usize + 1;
        let first = tap.saturating_sub(self.radius);
        let skipped = self.radius.saturating_sub(tap);
        let width = self.radius * 2;
        let count = (width - skipped).min(source.len() - first);
        let k = phase as usize * width + skipped;
        let a = &self.rows[k..k + count];
        let b = &self.rows[k + width..k + width + count];
        let mut sum = [0.; 4];
        for ((s, &lo), &hi) in source[first..first + count].iter().zip(a).zip(b) {
            sum[0] += s[0] * lo;
            sum[1] += s[1] * lo;
            sum[2] += s[0] * hi;
            sum[3] += s[1] * hi;
        }
        std::array::from_fn(|i| sum[i] + (sum[i + 2] - sum[i]) * alpha)
    }
}

struct Chop<'a> {
    hit: &'a Hit,
    source: &'a [[f32; 2]],
    step: f64,
    start: usize,
    frames: usize,
}

impl Chop<'_> {
    fn mix(&self, output: &mut [[f32; 2]], filter: Option<&Filter>) {
        let dst = &mut output[self.start..self.start + self.frames];
        let last = self.frames - 1;
        // Sub-millisecond attack and a 4 ms de-click on every cut, including
        // an early end of the recording. Reverse the faded slice as a unit.
        for i in 0..self.frames {
            let frame = match filter {
                None => self.source[i],
                Some(f) => f.frame(self.source, i as f64 * self.step),
            };
            let x = (i as f32 / 24.).min((last - i) as f32 / 192.).min(1.);
            let gain = self.hit.velocity * x * x * (3. - 2. * x);
            let out = &mut dst[if self.hit.reverse { last - i } else { i }];
            out[0] += frame[0] * gain;
            out[1] += frame[1] * gain;
        }
    }
}

pub(super) fn render(
    source: &Sample,
    bpm: f32,
    length: f32,
    hits: &[Hit],
    limit: usize,
) -> Result<Arc<Sample>> {
    ensure!((30.0..=300.).contains(&bpm), "Invalid sample tempo");
    ensure!((1..=256).contains(&hits.len()), "Use 1–256 sample hits");
    let frame = |beat: f32| (f64::from(beat) * 60. * RATE as f64 / f64::from(bpm)).round() as usize;
    let size = frame(length);
    ensure!(
        length >= 0.01 && size <= MAX_LENGTH,
        "Sample clips must last at most 60 seconds"
    );
    ensure!(size <= limit, "Project audio limit reached");
    let peak = source.peak(0, source.frames.len());
    ensure!(peak > 0., "The selected sample is silent");
    let onset = source
        .frames
        .iter()
        .position(|s| s[0].abs().max(s[1].abs()) >= peak * 0.002)
        .unwrap_or(0);
    let mut work = 0;
    let mut chops = Vec::with_capacity(hits.len());
    for hit in hits {
        let end = hit.start + hit.duration;
        ensure!(
            (0.0..length).contains(&hit.start) && hit.duration > 0. && end <= length + 0.0001,
            "Keep sample hits inside the clip"
        );
        ensure!(
            (-36.0..=36.).contains(&hit.semitones) && (0.0..=1.).contains(&hit.velocity),
            "Sample pitch must be within ±36 semitones and velocity within 0–1"
        );
        ensure!(
            (0.0..source.seconds()).contains(&hit.offset),
            "Sample offset is outside the recording"
        );
        let step = f64::from(source.rate) / RATE as f64 * (f64::from(hit.semitones) / 12.).exp2();
        // A nonzero offset is an exact cut in source seconds. Automatic
        // trimming keeps 2 ms before the transient at the requested pitch.
        let offset = if hit.offset == 0. {
            onset.saturating_sub((step * 96.).ceil() as usize)
        } else {
            (f64::from(hit.offset) * f64::from(source.rate)).floor() as usize
        };
        let start = frame(hit.start);
        let available = ((source.frames.len() - offset) as f64 / step).ceil() as usize;
        let frames = (frame(end).min(size) - start).min(available);
        ensure!(frames >= 3, "Sample hit is too short");
        let used = ((frames as f64 * step).ceil() as usize).min(source.frames.len() - offset);
        work += used.max(frames);
        ensure!(
            work <= MAX_WORK,
            "Split this dense sample pattern into shorter clips"
        );
        chops.push(Chop {
            hit,
            source: &source.frames[offset..offset + used],
            step,
            start,
            frames,
        });
    }
    let mut output = vec![[0.; 2]; size];
    // Reuse coefficients across equal pitches, and a single unity-bandwidth
    // filter for all upsampling. Native 48 kHz hits bypass filtering entirely.
    chops.sort_by(|a, b| a.step.total_cmp(&b.step));
    let mut filter = None;
    let mut last_scale = 0.;
    for chop in chops {
        if chop.step == 1. {
            chop.mix(&mut output, None);
        } else {
            let scale = chop.step.max(1.);
            if scale != last_scale {
                filter = Some(Filter::new(scale));
                last_scale = scale;
            }
            chop.mix(&mut output, filter.as_ref());
        }
    }
    let mix_peak = output.iter().flatten().fold(0_f32, |p, x| p.max(x.abs()));
    ensure!(mix_peak > 1e-7, "The selected sample hits are silent");
    // One shared gain preserves the stereo image, accents and overlap.
    let gain = (0.68 / peak).min(8.).min(0.8 / mix_peak);
    let mut wav = Cursor::new(Vec::with_capacity(size * 6 + 128));
    let mut writer = hound::WavWriter::new(
        &mut wav,
        hound::WavSpec {
            channels: 2,
            sample_rate: RATE as u32,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for frame in output {
        for value in frame {
            writer.write_sample((value * gain * 8_388_607.).round() as i32)?;
        }
    }
    writer.finalize()?;
    Sample::decode(wav.into_inner(), limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(rate: u32, len: usize, frame: impl Fn(usize) -> [i16; 2]) -> Arc<Sample> {
        let mut data = Cursor::new(Vec::new());
        let mut writer = hound::WavWriter::new(
            &mut data,
            hound::WavSpec {
                channels: 2,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..len {
            for value in frame(i) {
                writer.write_sample(value).unwrap();
            }
        }
        writer.finalize().unwrap();
        Sample::decode(data.into_inner(), len).unwrap()
    }

    fn hit() -> Hit {
        serde_json::from_str(r#"{"start":0,"duration":0.02}"#).unwrap()
    }

    #[test]
    fn chops_trim_quiet_lead_and_reverse_only_the_selected_audio() {
        let source = recording(48_000, 4800, |i| match i {
            0..1200 => [0, 0],
            1200..2400 => [16000, -8000],
            _ => [-8000, 4000],
        });
        let hits = [
            hit(),
            Hit {
                start: 0.04,
                reverse: true,
                ..hit()
            },
            Hit {
                start: 0.06,
                offset: 0.05,
                ..hit()
            },
        ];
        let result = render(&source, 60., 0.1, &hits, 4800).unwrap();
        assert_eq!((result.rate, result.frames.len()), (48_000, 4800));
        assert_eq!(result.peak(0, 96), 0.);
        assert!((result.frames[96][0] - 0.544).abs() < 0.0001);
        assert_eq!(result.peak(959, 1921), 0.);
        assert!(
            result.frames[..960]
                .iter()
                .eq(result.frames[1920..2880].iter().rev())
        );
        assert!(result.frames[3000][0] < -0.25);
        assert_eq!(result.peak(3839, 4800), 0.);
    }

    #[test]
    fn stereo_chords_keep_headroom_and_stop_at_the_source_end() {
        let source = recording(48_000, 480, |_| [24000, -12000]);
        let hits: Vec<_> = (0..8).map(|_| hit()).collect();
        let result = render(&source, 60., 0.02, &hits, 960).unwrap();
        let [l, r] = result.frames[50];
        assert!((l - 0.8).abs() < 0.0001 && (r + 0.4).abs() < 0.0001);
        assert_eq!(result.frames[0], [0.; 2]);
        assert_eq!(result.peak(479, 960), 0.);
    }

    #[test]
    fn pitch_up_doubles_the_note_and_rejects_aliases_above_output_nyquist() {
        let source = recording(44_100, 4410, |i| {
            let wave = |hz: f64| ((2. * PI * hz * i as f64 / 44_100.).sin() * 16000.) as i16;
            [wave(1000.), wave(17000.)]
        });
        let hits = [Hit {
            semitones: 12.,
            ..hit()
        }];
        let result = render(&source, 60., 0.02, &hits, 960).unwrap();
        for (i, &[lo, hi]) in result.frames.iter().enumerate().take(720).skip(100) {
            let expected = (2. * PI * 2000. * i as f64 / RATE as f64).sin() as f32 * 0.544;
            assert!((lo - expected).abs() < 0.001 && hi.abs() < 0.001);
        }
    }

    #[test]
    fn rejects_invalid_or_over_budget_performances() {
        let source = recording(48_000, RATE, |_| [9000, 7000]);
        let run = |h| render(&source, 60., 0.02, &[h], 960);
        for h in [
            Hit {
                start: -1.,
                ..hit()
            },
            Hit {
                duration: 0.03,
                ..hit()
            },
            Hit {
                offset: 1.,
                ..hit()
            },
            Hit {
                semitones: f32::NAN,
                ..hit()
            },
            Hit {
                velocity: 0.,
                ..hit()
            },
        ] {
            assert!(run(h).is_err());
        }
        assert!(render(&source, 60., 0.02, &[hit()], 959).is_err());
        assert!(render(&source, 60., 61., &[hit()], usize::MAX).is_err());
        let dense: Vec<_> = (0..257)
            .map(|_| Hit {
                duration: 1.,
                ..hit()
            })
            .collect();
        assert!(render(&source, 60., 1., &dense[..256], RATE).is_err());
        assert!(render(&source, 60., 1., &dense, RATE).is_err());
    }
}
