use super::*;
use crate::model::StretchMode;
const R: u32 = 8000;
fn tone(hz: f32, n: usize) -> Vec<Frame> {
    (0..n)
        .map(|i| [(TAU * hz * i as f32 / R as f32).sin() * 0.4; 2])
        .collect()
}
fn freq(x: &[Frame]) -> f32 {
    let crossings: Vec<_> = x
        .windows(2)
        .enumerate()
        .filter(|(i, v)| *i > x.len() / 5 && *i < 4 * x.len() / 5 && v[0][0] < 0. && v[1][0] >= 0.)
        .map(|(i, v)| i as f32 - v[0][0] / (v[1][0] - v[0][0]))
        .collect();
    (crossings.len() - 1) as f32 * R as f32 / (crossings.last().unwrap() - crossings[0])
}
#[test]
fn stretch_pitch() {
    let x = tone(337., 4000);
    for s in [0.7, 1.4] {
        let y = stretch::render(
            &x,
            R,
            &[(0., 0.), (s, 1.)],
            s * 0.5,
            0.,
            None,
            StretchMode::Music,
            &|| false,
        )
        .unwrap();
        assert_eq!(y.len(), (4000. * s) as usize);
        assert!((freq(&y) - 337.).abs() < 0.6, "{}", freq(&y))
    }
}
#[test]
fn marker() {
    let mut x = vec![[0.; 2]; 4000];
    x[1600] = [1.; 2];
    for m in [StretchMode::Drums, StretchMode::Music] {
        let y = stretch::render(
            &x,
            R,
            &[(0., 0.), (0.31, 0.2), (0.5, 0.5)],
            0.5,
            0.,
            None,
            m,
            &|| false,
        )
        .unwrap();
        let i = y
            .iter()
            .enumerate()
            .max_by(|a, b| peak(*a.1).total_cmp(&peak(*b.1)))
            .unwrap()
            .0;
        assert!(i.abs_diff(2480) < 32, "{i}")
    }
}
#[test]
fn loudness() {
    let x: Vec<_> = (0..24000)
        .map(|i| [(TAU * 997. * i as f32 / 48000.).sin() * 10f32.powf(-23. / 20.); 2])
        .collect();
    let l = analysis::levels(&x, 48000).lufs.unwrap();
    assert!((l + 23.).abs() < 0.15, "{l}")
}
#[test]
fn pulse_and_key() {
    let mut x = vec![[0.; 2]; 24000];
    for i in (0..24000).step_by(4000) {
        x[i] = [1.; 2]
    }
    assert!((analysis::tempo(&x, R, None).unwrap().bpm - 120.).abs() < 1.);
    let mut music = Vec::new();
    for chord in [[60, 64, 67], [65, 69, 72], [55, 59, 62], [60, 64, 67]] {
        let mut block = vec![[0.; 2]; 2000];
        for note in chord {
            for (v, s) in block
                .iter_mut()
                .zip(tone(440. * 2f32.powf((note - 69) as f32 / 12.), 2000))
            {
                v[0] += s[0]
            }
        }
        music.extend(block)
    }
    assert_eq!(analysis::key(&music, R).unwrap().0, "C major")
}
#[test]
fn correction() {
    let y = tune::tune(
        &tone(432., 4000),
        R,
        &tune::Tuning {
            glide_ms: 0.,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert!((freq(&y) - 440.).abs() < 1.5, "{}", freq(&y))
}
#[test]
fn restoration() {
    let x = tone(200., 4000);
    let clipped: Vec<_> = x.iter().map(|v| v.map(|a| a.clamp(-0.25, 0.25))).collect();
    let fixed = repair::declip(&clipped);
    assert!(fixed[10][0] > fixed[8][0] && fixed.iter().all(|&v| peak(v) <= 1.));
    let mut noisy = x.clone();
    let mut rand = 42u32;
    for (i, f) in noisy.iter_mut().enumerate() {
        rand = rand.wrapping_mul(1664525).wrapping_add(1013904223);
        *f = [if i < 1000 { 0. } else { f[0] } + 0.1 * (rand as f32 / u32::MAX as f32 - 0.5); 2]
    }
    let clean = repair::denoise(&noisy, R, Some((0., 0.1)), 1., &|| false).unwrap();
    let err = |s: &[Frame]| {
        (1400..3800)
            .map(|i| (s[i][0] - x[i][0]).powi(2))
            .sum::<f32>()
    };
    assert!(err(&clean) < err(&noisy));
    let s = separate::stems(&noisy, R, &|| false).unwrap();
    for (i, v) in noisy.iter().enumerate() {
        for c in 0..2 {
            assert!(
                (s.drums[i][c] + s.bass[i][c] + s.vocals[i][c] + s.other[i][c] - v[c]).abs() < 1e-6
            )
        }
    }
}
#[test]
fn envelope() {
    let mut x = vec![[0.; 2]; 3200];
    for h in 1..=24 {
        let gain = (-((h as f32 - 10.) / 3.).powi(2)).exp() + 0.05;
        for (v, f) in x.iter_mut().zip(tone(100. * h as f32, 3200)) {
            v[0] += gain * f[0]
        }
    }
    let band = |formant| {
        let y =
            stretch::render(&x, R, &[], 0.4, 7., formant, StretchMode::Voice, &|| false).unwrap();
        analysis::spectrum(&y, R)[5]
    };
    assert!(band(Some(0.)) > band(None))
}

#[test]
fn prepared_map() {
    use crate::{
        files::Sample,
        model::{Clip, Clock, TempoChange, WarpMarker},
    };
    let sample = Sample::transient(tone(300., 4000), R);
    let mut clip = Clip::new("clip", 0., 1.);
    let clock = Clock::new(
        120.,
        &[TempoChange {
            beat: 2.,
            bpm: 60.,
            ramp: true,
        }],
    );
    clip.time.stretch = 1.5;
    clip.offset = 0.125;
    let first = stretch::prepared(&sample, &clip, &clock);
    clip.start = 3.;
    clip.length = 2.;
    let moved = stretch::prepared(&sample, &clip, &clock);
    assert!(Arc::ptr_eq(&first.sample, &moved.sample));
    assert_eq!(moved.offset, 0.1875);
    clip.start = 0.;
    clip.offset = 0.;
    clip.time.source_bpm = Some(120.);
    let ramp = stretch::prepared(&sample, &clip, &clock);
    assert!((ramp.sample.seconds() as f64 - clock.seconds(1.)).abs() < 0.001);
    clip.time.markers.push(WarpMarker {
        source: 0.125,
        beat: 0.,
    });
    clip.time.markers.push(WarpMarker {
        source: 0.375,
        beat: 1.,
    });
    clip.reverse = true;
    let warped = stretch::prepared(&sample, &clip, &clock);
    assert!(warped.reversed);
    assert!((warped.offset - clock.seconds(1.) / 2.).abs() < 1e-6);
}
