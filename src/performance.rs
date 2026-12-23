//! Repeatable release-mode CPU benchmark. Run alone with --ignored --nocapture.
use crate::{
    audio::Renderer,
    model::*,
    studio::{Dock, Studio},
};
use eframe::{App, egui::*};
use std::{hint::black_box, time::Instant};

pub(crate) fn dense() -> Project {
    dense_tracks(48)
}
pub(crate) fn dense_tracks(count: usize) -> Project {
    let mut song = Project::default();
    let clips = (32 * 48 / count.max(1)).max(1);
    for i in 0..count {
        let mut t = Track::new(&format!("Channel {i}"), Sound::SYNTHS[i % 6]);
        t.volume_db = -28.;
        t.space = 0.18;
        t.delay = 0.12;
        for k in 0..clips {
            let mut c = Clip::new("Sequence", k as f32 * 64., 64.);
            for j in 0..64 {
                c.add(36 + ((i + j) % 36) as u8, j as f32, 1., 0.7);
            }
            t.clips.push(c);
        }
        song.tracks.push(t);
    }
    song
}
fn render(song: &Project, label: &str) {
    let now = Instant::now();
    let mut r = Renderer::new(song, 48000, false);
    let prep = now.elapsed().as_secs_f64() * 1000.;
    let mut blocks = Vec::with_capacity(375);
    for _ in 0..375 {
        let t = Instant::now();
        for _ in 0..256 {
            black_box(r.next().unwrap());
        }
        blocks.push(t.elapsed().as_secs_f64() * 1000.);
    }
    let speed = 2000. / blocks.iter().sum::<f64>();
    blocks.sort_by(f64::total_cmp);
    println!(
        "{label} 48k stereo init {prep:.2} ms, {speed:.1}x real time, block p95 {:.3} ms of 5.333 ms",
        blocks[356]
    );
}
fn ui(song: &Project, dock: Dock, label: &str) {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut f = eframe::Frame::_new_kittest();
    s.project = song.clone();
    s.select(0, Some(0));
    s.note = Some(0);
    s.dock = dock;
    let mut times = vec![];
    for i in 0..35 {
        s.beat = i as f32 * 0.125;
        let now = Instant::now();
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
                ..Default::default()
            },
            |ctx| s.update(ctx, &mut f),
        );
        black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
        if i >= 5 {
            times.push(now.elapsed().as_secs_f64() * 1000.)
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{label} CPU frame + tessellation p50 {:.3} ms, p95 {:.3} ms",
        times[15], times[28]
    );
}
#[test]
#[ignore = "performance test, run separately in release mode"]
fn studio_performance() {
    let demo = Project::demo();
    let mut song = dense();
    song.validate().unwrap();
    let now = Instant::now();
    for _ in 0..100 {
        let snapshot = black_box(song.clone());
        assert_eq!(black_box(&song), &snapshot);
    }
    println!(
        "98,304 notes snapshot + compare mean {:.3} ms",
        now.elapsed().as_secs_f64() * 10.
    );
    let mut engine = Renderer::new(&song, 48000, true);
    let mut solo = song.clone();
    solo.tracks[0].solo = true;
    let mut toggles = Vec::with_capacity(100);
    for i in 0..100 {
        let (from, to) = if i % 2 == 0 {
            (&song, &solo)
        } else {
            (&solo, &song)
        };
        let now = Instant::now();
        engine.refresh(from, to);
        toggles.push(now.elapsed().as_secs_f64() * 1000.);
        for _ in 0..256 {
            black_box(engine.next().unwrap());
        }
    }
    toggles.sort_by(f64::total_cmp);
    println!(
        "48 tracks / 98,304 notes solo toggle p95 {:.3} ms",
        toggles[94]
    );
    render(&demo, "Demo");
    render(&song, "48 channels, 48 voices + FX");
    let song64 = dense_tracks(64);
    song64.validate().unwrap();
    render(&song64, "64 channels, 64 voices + FX");
    let song128 = dense_tracks(128);
    song128.validate().unwrap();
    render(&song128, "128 channels, 128 voices + FX");
    ui(&demo, Dock::Mixer, "Demo");
    ui(&song, Dock::Mixer, "48 tracks / 98,304 notes");
    ui(&song64, Dock::Mixer, "64 tracks");
    ui(&song128, Dock::Mixer, "128 tracks");
    let mut t = Track::new("Long MIDI", Sound::Keys);
    let mut c = Clip::new("Continuous", 0., 4096.);
    for i in 0..100_000 {
        c.add(48 + (i % 30) as u8, (i / 7) as f32 * 0.25, 0.18, 0.7);
    }
    t.clips.push(c);
    song.tracks = vec![t];
    song.validate().unwrap();
    ui(&song, Dock::Editor, "100,000 notes, one clip");
}

#[test]
#[ignore = "performance test, run separately in release mode"]
fn reading_recordings_between_samples() {
    for rate in [48_000, 44_100] {
        let sound = (0..rate * 4).map(|n| [(n as f32 * 0.05).sin() * 0.2; 2]);
        let mut song = Project {
            samples: vec![crate::files::Sample::transient(sound.collect(), rate)],
            ..Default::default()
        };
        for i in 0..48 {
            let mut t = Track::new(&format!("Take {i}"), Sound::Audio);
            let mut c = Clip::new("Take", 0., 16.);
            c.sample = Some(0);
            c.repeat = true;
            t.clips.push(c);
            song.tracks.push(t);
        }
        render(&song, &format!("48 recordings at {rate} Hz,"));
    }
}

/// Producer's check runs after every batch of edits, so it sets the pace of a session.
#[test]
#[ignore = "performance test, run separately in release mode"]
fn measuring_a_passage_after_an_edit() {
    let song = std::path::Path::new("examples/last-light/last-light.vibe");
    let (p, _) = crate::files::load(song).unwrap();
    let t = std::time::Instant::now();
    let frames = crate::audio::render_range(&p, 64., 112., None, true, &|| false).unwrap();
    let rendered = t.elapsed();
    let levels = crate::dsp::analysis::levels(&frames, crate::audio::EXPORT_RATE);
    let measured = t.elapsed() - rendered;
    println!(
        "{:.1}s of {} tracks: rendered in {rendered:.2?}, measured in {measured:.2?}",
        levels.seconds,
        p.tracks.len(),
    );
    assert!(measured < rendered);
}

/// A recorded mod wheel is thousands of points, and every one shapes every note.
#[test]
#[ignore = "performance test, run separately in release mode"]
fn compiling_a_recorded_performance() {
    let mut song = Project::default();
    let mut t = Track::new("Strings", Sound::Pad);
    let mut c = Clip::new("Take", 0., 256.);
    for i in 0..256 {
        c.add(48 + (i % 24) as u8, i as f32, 1., 0.7);
    }
    for i in 0..4096 {
        c.controls.push(ControlPoint {
            beat: i as f32 / 16.,
            control: Control::Modulation,
            value: (i % 100) as f32 / 100.,
            glide: true,
        });
    }
    t.clips.push(c);
    song.tracks.push(t);
    song.validate().unwrap();
    let now = Instant::now();
    black_box(Renderer::new(&song, 48000, true));
    println!("256 notes under 4,096 controls: {:.2?}", now.elapsed());
    let c = &mut song.tracks[0].clips[0];
    c.controls.clear();
    c.notes = (0..10_000)
        .map(|i| {
            let mut n = Note::new(48 + (i % 24) as u8, i as f32 / 40., 0.02, 0.7);
            n.expression.articulation = Articulation::Legato;
            n
        })
        .collect::<Vec<_>>()
        .into();
    song.validate().unwrap();
    let now = Instant::now();
    black_box(Renderer::new(&song, 48000, true));
    println!("10,000 legato notes: {:.2?}", now.elapsed());
}

#[test]
#[ignore = "performance test, run separately in release mode"]
fn exporting_stems() {
    let song = std::path::Path::new("examples/last-light/last-light.vibe");
    let (mut p, _) = crate::files::load(song).unwrap();
    // A verse is long enough to compare. Every track still gets its own file.
    for t in &mut p.tracks {
        let clips: Vec<_> = t.clips.iter().filter(|c| c.end() <= 64.).cloned().collect();
        t.clips = clips.into();
    }
    let dir = tempfile::tempdir().unwrap();
    for normalize in [false, true] {
        let now = Instant::now();
        let stems = crate::audio::Stems {
            normalize,
            ..Default::default()
        };
        let done = stems.export(&p, dir.path(), &Default::default()).unwrap();
        println!(
            "{:.2?}, normalize {normalize}: {}",
            now.elapsed(),
            &done[..18]
        );
    }
}

fn fingerprint(frames: &[[f32; 2]]) -> String {
    let hash = frames.iter().flatten().fold(0xcbf29ce484222325u64, |h, v| {
        (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3)
    });
    format!("{} frames, {hash:016x}", frames.len())
}
// Chords, a drum hit every half second and a little noise.
fn recording(seconds: usize) -> Vec<[f32; 2]> {
    let mut noise = 42u32;
    (0..seconds * 48_000)
        .map(|i| {
            let t = i as f32 / 48_000.;
            let root = [110., 146.83, 164.81, 98.][i / 96_000 % 4];
            let chord: f32 = [1., 1.26, 1.5, 2.01, 3.02]
                .map(|k| (std::f32::consts::TAU * (root * k * t).fract()).sin())
                .iter()
                .sum();
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = noise as f32 / u32::MAX as f32 - 0.5;
            let hit = hiss * (-((i % 24_000) as f32) / 900.).exp();
            [
                chord * 0.08 + hit * 0.7 + hiss * 0.01,
                chord * 0.07 - hit * 0.5,
            ]
        })
        .collect()
}

/// Compare the printed lines before and after an optimization of the engine.
#[test]
#[ignore = "prints fingerprints, run separately in release mode"]
fn sound_fingerprints() {
    use crate::dsp::{stretch, tune};
    let x = recording(8);
    let maps: [&[(f64, f64)]; 2] = [&[(0., 0.), (11.2, 8.)], &[(0., 0.), (3., 4.), (7., 6.)]];
    for (i, mode) in [StretchMode::Music, StretchMode::Voice, StretchMode::Drums]
        .into_iter()
        .enumerate()
    {
        for (map, pitch, formant) in [
            (maps[0], 0., None),
            (maps[1], 0., None),
            (maps[1], 3., Some(0.)),
            (&[][..], -5., Some(2.)),
        ] {
            let y = stretch::render(&x, 48000, map, 8., pitch, formant, mode, &|| false).unwrap();
            println!("stretch {i} {pitch}: {}", fingerprint(&y));
        }
    }
    let y = tune::tune(&x, 48000, &Default::default(), &|| false).unwrap();
    println!("tune: {}", fingerprint(&y));
    use Control::*;
    let mut song = Project::default();
    for (i, sound) in Sound::SYNTHS.into_iter().enumerate() {
        let mut t = Track::new("Take", sound);
        let mut c = Clip::new("Take", 0.5, 16.);
        for j in 0..64 {
            let mut n = Note::new(
                40 + (j * 7 % 30) as u8,
                (j / 2) as f32 * 0.5,
                0.3 + (j % 3) as f32 * 0.3,
                0.7,
            );
            use Articulation::*;
            n.expression.articulation = [
                Normal, Staccato, Legato, Slide, Legato, Accent, Mute, Slide, Trill, Tremolo,
                Pizzicato,
            ][j % 11];
            c.notes.push(n);
        }
        for j in 0..600 {
            c.controls.push(ControlPoint {
                beat: (j / 3) as f32 * 0.08,
                control: [
                    PitchBend,
                    Modulation,
                    Expression,
                    Sustain,
                    Pressure,
                    Cc(1),
                    Cc(7),
                    Cc(11),
                ][(j * 5 + i) % 8],
                value: (j * 37 % 100) as f32 / 100.,
                glide: j % 4 != 0,
            });
        }
        t.clips.push(c);
        song.tracks.push(t);
    }
    song.validate().unwrap();
    let y = crate::audio::render_range(&song, 0., 18., None, true, &|| false).unwrap();
    println!("expression: {}", fingerprint(&y));
    let fx = ChannelFx {
        high_pass: Some(60.),
        gate: Some(Default::default()),
        compressor: Some(Compressor {
            threshold_db: -30.,
            ..Default::default()
        }),
        echo: Some(Default::default()),
        reverb: Some(Default::default()),
        limiter_db: Some(-3.),
        eq: vec![Band {
            kind: BandKind::Peak,
            freq: 900.,
            gain_db: 4.,
            q: 1.,
        }],
        ..Default::default()
    };
    for t in &mut song.tracks {
        t.fx = fx.clone();
        t.delay = 0.3;
        t.space = 0.3;
    }
    let y = crate::audio::render_range(&song, 0., 18., None, true, &|| false).unwrap();
    println!("strip: {}", fingerprint(&y));
    for (target, a, b) in [
        (AutomationTarget::ReverbDecay, 0.5, 3.),
        (AutomationTarget::EchoFeedback, 0.1, 0.7),
        (AutomationTarget::CompThreshold, -40., -5.),
    ] {
        for t in &mut song.tracks {
            t.automation.0.push(AutomationLane {
                id: ObjectId::new(),
                target,
                bypass: false,
                points: vec![AutomationPoint::new(0., a), AutomationPoint::new(16., b)].into(),
            });
        }
    }
    let now = Instant::now();
    let y = crate::audio::render_range(&song, 0., 18., None, true, &|| false).unwrap();
    println!("automated strip: {}", fingerprint(&y));
    println!("Six full channel strips, 18 beats: {:.2?}", now.elapsed());
}

/// The wait between moving a pitch knob on a long take and having the result.
#[test]
#[ignore = "performance test, run separately in release mode"]
fn treating_a_long_recording() {
    let mut song = Project::default();
    song.samples
        .push(crate::files::Sample::transient(recording(180), 48_000));
    let mut t = Track::new("Vocal", Sound::Audio);
    let mut c = Clip::new("Take", 0., 300.);
    c.sample = Some(0);
    t.clips.push(c);
    song.tracks.push(t);
    let mut live = Renderer::new(&song, 48000, true);
    live.seek(100.);
    for pitch in [2., 3.] {
        let old = song.clone();
        song.tracks[0].clips[0].time.pitch = pitch;
        let now = Instant::now();
        live.refresh_live(&old, &song);
        println!(
            "Playhead preview, 3 minute take, {pitch} semitones: {:.2?}",
            now.elapsed()
        );
        let peak = (0..2048)
            .map(|_| live.next().unwrap()[0].abs())
            .skip(512)
            .fold(0., f32::max);
        assert!(peak > 0.01);
    }
}

/// Five minutes of a sung line, or of held triads.
fn played(chords: bool) -> Vec<[f32; 2]> {
    let rate = 48_000.;
    let scale = [57, 60, 62, 64, 67, 69, 67, 64];
    (0..300 * 48_000)
        .map(|i| {
            let t = i as f64 / rate;
            let slot = (t * if chords { 0.5 } else { 2. }) as usize;
            let into = t * if chords { 0.5 } else { 2. } % 1.;
            let edge = (into * 40.).min((1. - into) * 20.).min(1.);
            let notes: &[i32] = if chords { &[0, 4, 7] } else { &[0] };
            let v: f64 = notes
                .iter()
                .map(|n| {
                    let hz = 440. * 2f64.powf((scale[slot % 8] + n - 69) as f64 / 12.);
                    (1..7)
                        .map(|h| (std::f64::consts::TAU * hz * h as f64 * t).sin() / h as f64)
                        .sum::<f64>()
                })
                .sum();
            [(v * edge * 0.12) as f32; 2]
        })
        .collect()
}
#[test]
#[ignore = "performance test, run separately in release mode"]
fn listening_performance() {
    use crate::{dsp::transcribe::transcribe, files::Sample};
    use std::{
        sync::atomic::{AtomicBool, Ordering::Relaxed},
        time::Duration,
    };
    let line = played(false);
    for (name, x) in [("line", &line), ("chords", &played(true))] {
        let now = Instant::now();
        let notes = transcribe(x, 48_000, &|| false).unwrap();
        println!(
            "5 minutes of {name}: {} notes in {:.0} ms",
            notes.len(),
            now.elapsed().as_secs_f64() * 1000.
        );
    }
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let job = s.spawn(|| transcribe(&line, 48_000, &|| stop.load(Relaxed)));
        std::thread::sleep(Duration::from_millis(40));
        stop.store(true, Relaxed);
        let now = Instant::now();
        assert!(job.join().unwrap().is_none());
        println!(
            "stops {:.1} ms after cancelling",
            now.elapsed().as_secs_f64() * 1000.
        );
    });

    let mut song = Project::demo();
    song.samples = vec![Sample::from_frames(line, 48_000).unwrap()];
    let mut track = Track::new("Lead vocal", Sound::Audio);
    let mut clip = Clip::new("Lead vocal", 0., 600.);
    clip.sample = Some(0);
    track.clips = vec![clip].into();
    song.tracks.push(track);
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut f = eframe::Frame::_new_kittest();
    s.project = song;
    s.select(s.project.tracks.len() - 1, Some(0));
    let mut frame = |s: &mut Studio| {
        let now = Instant::now();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| s.update(ctx, &mut f));
        let waiting = out
            .shapes
            .iter()
            .any(|c| matches!(&c.shape, Shape::Text(t) if t.galley.text() == "Listening…"));
        black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
        (now.elapsed().as_secs_f64() * 1000., waiting)
    };
    // Let the window lay out once, with only the demo's MIDI on the page.
    let track = s.project.tracks.len() - 1;
    s.select(0, Some(0));
    s.open_score(&ctx);
    let mut before: Vec<_> = (0..40).map(|_| frame(&mut s).0).skip(5).collect();
    s.select(track, Some(0));
    s.open_score(&ctx);
    let (now, mut during) = (Instant::now(), vec![]);
    loop {
        let (ms, waiting) = frame(&mut s);
        during.push(ms);
        if !waiting && during.len() > 3 {
            break;
        }
        assert!(now.elapsed() < Duration::from_secs(60), "never finished");
        std::thread::sleep(Duration::from_millis(8));
    }
    println!(
        "on the page after {:.0} ms, {} frames",
        now.elapsed().as_secs_f64() * 1000.,
        during.len()
    );
    let mut after: Vec<_> = (0..40).map(|_| frame(&mut s).0).collect();
    for (name, times) in [
        ("before", &mut before),
        ("while listening", &mut during),
        ("after", &mut after),
    ] {
        times.sort_by(f64::total_cmp);
        println!(
            "frame {name} p50 {:.2} ms, worst {:.2} ms",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }
}
