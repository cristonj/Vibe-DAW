//! Check waveform continuity across edits, seeks, and transport changes.

use super::*;

const RATE: u32 = 48_000;

#[test]
fn changing_tempo_keeps_the_playing_recording_on_its_next_sample() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("phase.wav");
    let mut wav = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for i in 0..RATE * 3 {
        wav.write_sample(((i as f32 * 0.043).sin() * 22000.) as i16)?;
    }
    wav.finalize()?;
    let mut a = Project::default();
    files::add_audio(&mut a, &path, 0.)?;
    let mut reference = Renderer::new(&a, RATE, true);
    let mut live = Renderer::new(&a, RATE, true);
    live.seek(2.);
    reference.seek(2.);
    let mut peak = 0_f32;
    for bpm in [100.25, 120., 119., 96., 100.] {
        let mut b = a.clone();
        b.bpm = bpm;
        for _ in 0..256 {
            assert_eq!(live.next(), reference.next());
        }
        live.refresh(&a, &b);
        for _ in 0..512 {
            let actual = live.next().unwrap();
            assert_eq!(actual, reference.next().unwrap());
            peak = peak.max(actual[0].abs());
        }
        a = b;
    }
    assert!(peak > 0.05);
    Ok(())
}

fn bass() -> Project {
    let mut track = Track::new("Bass", Sound::Bass);
    let mut phrase = Clip::new("Pedal", 0., 4.);
    phrase.add(36, 0., 4., 0.9);
    track.clips.push(phrase);
    Project {
        bpm: 120.,
        tracks: vec![track],
        ..Project::default()
    }
}

#[test]
fn rapid_pitch_edits_never_splice_from_an_unheard_voice() {
    let first = bass();
    let mut middle = first.clone();
    middle.tracks[0].clips[0].notes[0].pitch = 48;
    let mut last = first.clone();
    last.tracks[0].clips[0].notes[0].pitch = 41;
    let mut live = Renderer::new(&first, RATE, true);
    let mut direct = Renderer::new(&first, RATE, true);
    for _ in 0..7341 {
        live.next();
        direct.next();
    }
    live.refresh(&first, &middle);
    live.refresh(&middle, &last);
    direct.refresh(&first, &last);
    for _ in 0..BLOCK {
        assert_eq!(live.next(), direct.next());
    }
}

#[test]
fn changing_a_sustained_pitch_blends_from_the_old_voice_to_the_new_one() {
    let p = bass();
    let mut q = p.clone();
    q.tracks[0].clips[0].notes[0].pitch = 37;
    let mut live = Renderer::new(&p, RATE, true);
    let mut old = Renderer::new(&p, RATE, true);
    let mut new = Renderer::new(&q, RATE, true);
    for _ in 0..7341 {
        live.next();
        old.next();
        new.next();
    }
    live.refresh(&p, &q);
    let mut difference = 0_f32;
    for n in 0..512 {
        let (a, b, c) = (
            live.next().unwrap()[0],
            old.next().unwrap()[0],
            new.next().unwrap()[0],
        );
        if n == 0 {
            assert_eq!(a, b);
        }
        if n >= 224 {
            assert!((a - c).abs() < 1e-5);
        }
        difference = difference.max((b - c).abs());
    }
    assert!(difference > 0.01);
}

#[test]
fn disabling_the_last_echo_fades_its_tail() {
    let mut p = bass();
    p.tracks[0].delay = 0.9;
    p.tracks[0].clips[0].notes[0].duration = 0.25;
    let mut q = p.clone();
    q.tracks[0].delay = 0.;
    let mut live = Renderer::new(&p, RATE, true);
    let mut unchanged = Renderer::new(&p, RATE, true);
    for _ in 0..19000 {
        live.next();
        unchanged.next();
    }
    live.refresh(&p, &q);
    let mut peak = 0_f32;
    for n in 1..=256 {
        let a = live.next().unwrap()[0];
        let b = unchanged.next().unwrap()[0];
        let expected = b * (1. - n as f32 / 192.).max(0.);
        assert!((a - expected).abs() < 1e-5);
        peak = peak.max(a.abs());
    }
    assert!(peak > 0.005);
}

#[test]
fn a_queued_song_end_cannot_stop_a_new_seek() {
    let meter = Arc::new(Meter::default());
    let (mut tx, rx) = rtrb::RingBuffer::new(4);
    let mut fill = device_writer(2, rx, meter.clone());
    for epoch in [0, 1] {
        assert!(
            tx.push(Block {
                generation: 0,
                epoch,
                frames: [[0.125; 2]; BLOCK],
                beat: if epoch == 0 { 100. } else { 2. },
                peak: 0.125,
                levels: [0.; MAX_TRACKS],
                finished: epoch == 0
            })
            .is_ok()
        );
    }
    meter.epoch.store(1, Relaxed);
    let mut out = [0f32; BLOCK * 2];
    fill(&mut out);
    assert_ne!(meter.ended.load(Relaxed), meter.epoch.load(Relaxed));
    assert_eq!(meter.beat.load(Relaxed), 0);
    fill(&mut out);
    assert_eq!(f32::from_bits(meter.beat.load(Relaxed)), 2.);
    assert_eq!(meter.missing.load(Relaxed), 0);
}

#[test]
fn first_wasapi_burst_fits_before_the_driver_period_is_known() {
    let meter = Arc::new(Meter::default());
    let (mut tx, rx) = rtrb::RingBuffer::new(queue_capacity(RATE));
    let mut fill = device_writer(2, rx, meter.clone());
    let initial = queue_target(RATE, 0);
    for n in 0..initial {
        assert!(
            tx.push(Block {
                generation: 0,
                epoch: 0,
                frames: std::array::from_fn(|i| [(n * BLOCK + i + 1) as f32; 2]),
                beat: 0.,
                peak: 0.,
                levels: [0.; MAX_TRACKS],
                finished: false
            })
            .is_ok()
        );
    }
    let mut out = [0f32; 1056 * 2];
    fill(&mut out);
    for (i, frame) in out.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(*frame, [(i + 1) as f32; 2]);
    }
    assert_eq!(meter.missing.load(Relaxed), 0);
    let observed = meter.period.load(Relaxed);
    assert_eq!(observed, 1056);
    assert!(queue_target(RATE, observed) * BLOCK >= 1056 + RATE as usize / 40);
}

#[test]
fn large_startup_callback_waits_for_a_period_or_a_short_song_end() {
    for blocks in [2, 5] {
        let meter = Arc::new(Meter::default());
        let (mut tx, rx) = rtrb::RingBuffer::new(queue_capacity(RATE));
        let mut fill = device_writer(2, rx, meter.clone());
        let mut buf = [0.; 1056 * 2];
        for i in 0..blocks {
            assert!(
                tx.push(Block {
                    generation: 0,
                    epoch: 0,
                    frames: [[0.125; 2]; BLOCK],
                    beat: 1.,
                    peak: 0.125,
                    levels: [0.; MAX_TRACKS],
                    finished: blocks == 2 && i == 1,
                })
                .is_ok()
            );
            fill(&mut buf);
            if i + 1 != blocks {
                assert!(buf.iter().all(|&s| s == 0.));
            }
        }
        let audible = (blocks * BLOCK * 2).min(buf.len());
        assert!(buf[..audible].iter().all(|&s| s == 0.125));
        assert!(buf[audible..].iter().all(|&s| s == 0.));
        assert_eq!(meter.missing.load(Relaxed), 0);
    }
}

#[test]
fn late_device_can_catch_up_before_the_next_render() {
    // Two 20 ms cycles of variable device requests. The first callback
    // arrives 22 ms late and the next four are now due, back to back.
    let meter = Arc::new(Meter::default());
    let (mut tx, rx) = rtrb::RingBuffer::new(queue_capacity(RATE));
    let mut fill = device_writer(2, rx, meter.clone());
    let mut buf = [0.; 480 * 2];
    fill(&mut buf);
    let target = queue_target(RATE, meter.period.load(Relaxed));
    assert_eq!(target, 7);
    for _ in 0..target {
        assert!(
            tx.push(Block {
                generation: 0,
                epoch: 0,
                frames: [[0.25; 2]; BLOCK],
                beat: 0.,
                peak: 0.25,
                levels: [0.; MAX_TRACKS],
                finished: false,
            })
            .is_ok()
        );
    }
    for frames in [480, 96, 256, 128, 480] {
        let out = &mut buf[..frames * 2];
        fill(out);
        assert!(out.iter().all(|&s| s == 0.25));
    }
    assert_eq!(meter.missing.load(Relaxed), 0);
    for rate in [44_100, RATE, 96_000, 192_000] {
        assert_eq!(queue_target(rate, u32::MAX), queue_capacity(rate));
        assert!(queue_target(rate, 96) <= queue_target(rate, 480));
    }
}
#[test]
fn live_seek_starts_on_the_old_waveform_and_finishes_on_the_new_one() {
    let p = Project::demo();
    let mut old = Renderer::new(&p, RATE, true);
    let mut new = Renderer::new(&p, RATE, true);
    let mut live = Renderer::new(&p, RATE, true);
    for _ in 0..1800 {
        old.next();
        live.next();
    }
    let mut blend = live::SeekBlend::new();
    blend.capture(&mut live);
    live.seek(12.);
    blend.capture(&mut live); // a later target before the next rendered block
    live.seek(8.);
    new.seek(8.);
    let mut block = std::array::from_fn(|_| live.next().unwrap());
    let before = block;
    blend.apply(&mut block);
    assert_ne!(before[0], block[0]);
    for (i, frame) in block.into_iter().enumerate() {
        let a = old.next().unwrap();
        let b = new.next().unwrap();
        if i == 0 {
            assert_eq!(frame, a)
        }
        if i >= 143 {
            assert_eq!(frame, b)
        }
        for c in 0..2 {
            assert!(frame[c] >= a[c].min(b[c]) - 1e-6 && frame[c] <= a[c].max(b[c]) + 1e-6);
        }
    }
    assert_eq!(live.next(), new.next());
}

// Platform math libraries can round synthesized samples differently.
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#[test]
fn demo_render_matches_reference() {
    let mut renderer = Renderer::new(&Project::demo(), 48_000, false);
    // FNV-1a over both channels, before WAV quantization.
    let mut hash = 0xcbf29ce484222325u64;
    while let Some(frame) = renderer.next() {
        for byte in frame.into_iter().flat_map(f32::to_le_bytes) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    assert_eq!(hash, 15_415_701_898_102_762_251);
}
