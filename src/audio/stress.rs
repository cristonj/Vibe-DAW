//! Real-time integration exercise with a clocked stereo sink instead of a device.
//! Run explicitly in release mode, outside the parallel unit-test harness.
use super::*;
use cpal::traits::HostTrait;
use std::time::Instant;

#[test]
#[ignore = "timing-sensitive live playback test, run separately in release mode"]
fn live_edit_stress() {
    // This thread stands in for the Core Audio output callback. A background
    // timer can otherwise coalesce eight or more periods into a single wake.
    #[cfg(target_os = "macos")]
    mac_timing::playback();
    const RATE: u32 = 48_000;
    const SECONDS: u32 = 8;
    let mut song = crate::performance::dense();
    song.validate().unwrap();
    let meter = Arc::new(Meter::default());
    meter.generation.store(1, Relaxed);
    let (send, recv) = rtrb::RingBuffer::new(queue_capacity(RATE));
    let (control, worker) = live::launch(send, RATE, meter.clone()).unwrap();
    control
        .send(Command {
            exact_end: None,
            count: None,
            project: song.clone(),
            beat: 0.,
            playing: true,
            jump: false,
            generation: 1,
            epoch: 0,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while recv.slots() < queue_target(RATE, 0) {
        assert!(Instant::now() < deadline, "renderer failed to prime");
        thread::sleep(Duration::from_millis(1));
    }
    let mut fill = device_writer(2, recv, meter.clone());
    let now = Instant::now();
    let editor = thread::spawn(move || {
        #[cfg(target_os = "macos")]
        mac_timing::editing();
        let mut n = 0usize;
        while now.elapsed() < Duration::from_secs(SECONDS as u64) {
            tweak(&mut song, n);
            control
                .send(Command {
                    exact_end: None,
                    count: None,
                    project: song.clone(),
                    beat: 0.,
                    playing: true,
                    jump: false,
                    generation: 1,
                    epoch: 0,
                })
                .unwrap();
            n += 1;
            audio_wait(Duration::from_millis(8));
        }
        n
    });
    let mut frames = 0;
    let mut buf = [0f32; 960];
    let mut calls = 0;
    let mut max_callback = Duration::ZERO;
    let mut last_beat = 0.;
    let mut latest = Duration::ZERO;
    while frames < RATE * SECONDS {
        let deadline = now + Duration::from_secs_f64(frames as f64 / RATE as f64);
        let ahead = deadline.saturating_duration_since(Instant::now());
        if ahead > Duration::from_micros(250) {
            audio_wait(ahead - Duration::from_micros(250));
        }
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
        let count = [480, 96, 256, 128][calls % 4].min(RATE * SECONDS - frames);
        let out = &mut buf[..count as usize * 2];
        let t = Instant::now();
        latest = latest.max(t.saturating_duration_since(deadline));
        fill(out);
        max_callback = max_callback.max(t.elapsed());
        let beat = f32::from_bits(meter.beat.load(Relaxed));
        assert!(beat >= last_beat, "playhead rewound during editing");
        last_beat = beat;
        assert!(out.iter().all(|s| s.is_finite()));
        calls += 1;
        frames += count;
    }
    let commands = editor.join().unwrap();
    drop(fill);
    worker.join().unwrap();
    let missing = meter.missing.load(Relaxed);
    println!(
        "{SECONDS}s live, 48 channels / 98,304 notes, {commands} edits, {calls} callbacks at {RATE} Hz, {missing}/{frames} missing frames, slowest callback {max_callback:?}, beat {last_beat:.3}"
    );
    let applied = meter.applied.load(Relaxed);
    println!("{applied} updates applied to live engine, worst simulated sink lateness {latest:?}");
    if missing != 0 {
        println!(
            "First shortage after {} rendered frames",
            meter.first_gap.load(Relaxed)
        );
    }
    assert!(applied > 100, "worker did not publish changes");
    assert!(commands > 100);
    assert_eq!(missing, 0, "playback starved");
}
fn tweak(song: &mut Project, n: usize) {
    // Change notes, live FX, routing and a global timing parameter
    // while the device drains the real playback ring.
    let t = &mut song.tracks[n % 48];
    t.clips[0].notes[n % 64].pitch = 42 + (n % 30) as u8;
    t.pan = (n as f32 * 0.14).sin();
    t.volume_db = -24. - (n % 10) as f32;
    t.space = (n % 10) as f32 * 0.04;
    t.solo = n.is_multiple_of(79);
    song.tracks[(n + 47) % 48].solo = false;
    song.swing = (n % 20) as f32 / 40.;
}

// Drive CPAL with the same mixer and device writer. Silence the buffer before
// handing it back to the OS so a test run cannot unexpectedly play loud audio.
#[test]
#[ignore = "requires a real default output device"]
fn silent_device_edits() -> Result<()> {
    let device = super::devices::system()
        .default_output_device()
        .context("No output device")?;
    let cfg = device.default_output_config()?;
    let meter = Arc::new(Meter::default());
    let rate = cfg.sample_rate().0;
    let (send, recv) = rtrb::RingBuffer::new(queue_capacity(rate));
    let total = Arc::new(AtomicU32::new(0));
    fn silent<T: SizedSample + FromSample<f32> + 'static>(
        device: &cpal::Device,
        cfg: &cpal::StreamConfig,
        recv: rtrb::Consumer<Block>,
        meter: Arc<Meter>,
        total: Arc<AtomicU32>,
    ) -> Result<cpal::Stream> {
        let channels = cfg.channels as usize;
        let mut write = device_writer(channels, recv, meter.clone());
        Ok(device.build_output_stream(
            cfg,
            move |out: &mut [T], _| {
                write(out);
                out.fill(T::from_sample(0.));
                total.fetch_add((out.len() / channels) as u32, Relaxed);
            },
            move |_| meter.failed.store(true, Relaxed),
            None,
        )?)
    }
    let output = cfg.config();
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => silent::<f32>(&device, &output, recv, meter.clone(), total.clone()),
        SampleFormat::I16 => silent::<i16>(&device, &output, recv, meter.clone(), total.clone()),
        SampleFormat::U16 => silent::<u16>(&device, &output, recv, meter.clone(), total.clone()),
        SampleFormat::I32 => silent::<i32>(&device, &output, recv, meter.clone(), total.clone()),
        _ => bail!("Unsupported sample format"),
    }?;
    let (control, worker) = live::launch(send, rate, meter.clone())?;
    let mut song = crate::performance::dense();
    let mut edits = 0;
    stream.play()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        tweak(&mut song, edits);
        if edits.is_multiple_of(13) {
            song.bpm = 90. + (edits % 43) as f32;
        }
        let jump = edits.is_multiple_of(67);
        control
            .send(Command {
                exact_end: None,
                count: None,
                project: song.clone(),
                playing: true,
                generation: 0,
                epoch: if jump {
                    meter.epoch.fetch_add(1, Relaxed) + 1
                } else {
                    meter.epoch.load(Relaxed)
                },
                jump,
                beat: if jump { (edits % 32) as f32 } else { 0. },
            })
            .unwrap();
        thread::sleep(Duration::from_millis(8));
        edits += 1;
    }
    drop(stream);
    drop(control);
    worker.join().unwrap();
    let frames = total.load(Relaxed);
    let applied = meter.applied.load(Relaxed);
    let misses = meter.missing.load(Relaxed);
    println!(
        "10s silent CPAL output at {rate} Hz, {frames} device frames, {edits} edit commands including tempo and seeks, {applied} updates applied, {misses} missing frames"
    );
    let played = meter.played_frames.load(Relaxed);
    println!(
        "{played} rendered frames delivered, largest callback {} frames",
        meter.period.load(Relaxed)
    );
    if misses != 0 {
        println!(
            "First shortage after {} rendered frames",
            meter.first_gap.load(Relaxed)
        );
    }
    assert!(played > rate * 9);
    assert!(!meter.failed.load(Relaxed));
    assert!(frames > rate * 9 && applied > 100 && meter.beat.load(Relaxed) != 0);
    assert_eq!(misses, 0, "output starved");
    Ok(())
}

/// Playback on the real device while every core compiles something. The
/// output is silenced. Compare the queue's low mark before and after a change.
#[test]
#[ignore = "uses every core for ten seconds and needs an output device"]
fn playback_survives_a_busy_computer() -> Result<()> {
    let device = super::devices::system()
        .default_output_device()
        .context("No output device")?;
    let cfg = device.default_output_config()?;
    ensure!(cfg.sample_format() == SampleFormat::F32);
    let rate = cfg.sample_rate().0;
    let meter = Arc::new(Meter::default());
    let (send, recv) = rtrb::RingBuffer::new(queue_capacity(rate));
    let mut write = timed_device_writer(cfg.channels() as usize, rate, recv, meter.clone());
    let mut last: Option<Instant> = None;
    let gap = Arc::new(AtomicU32::new(0));
    let seen = gap.clone();
    let mut config = cfg.config();
    steady(&mut config);
    let stream = device.build_output_stream(
        &config,
        move |out: &mut [f32], info| {
            let now = Instant::now();
            if let Some(last) = last.replace(now) {
                seen.fetch_max((now - last).as_micros() as u32, Relaxed);
            }
            write(out, Some(info));
            out.fill(0.);
        },
        |_| {},
        None,
    )?;
    let (control, worker) = live::launch(send, rate, meter.clone())?;
    stream.play()?;
    control
        .send(Command {
            exact_end: None,
            count: None,
            project: crate::performance::dense(),
            playing: true,
            generation: 0,
            epoch: 0,
            jump: true,
            beat: 0.,
        })
        .unwrap();
    thread::sleep(Duration::from_secs(1));
    meter.dry.store(0, Relaxed);
    let calm = meter.lowest.swap(u32::MAX, Relaxed);
    let start = Instant::now();
    let cores = thread::available_parallelism()?.get();
    thread::scope(|s| {
        for n in 0..cores {
            s.spawn(move || {
                let mut x = n as u64;
                while start.elapsed() < Duration::from_secs(10) {
                    // Fresh pages on some cores, plain arithmetic on the rest.
                    if n % 4 == 0 {
                        let mut pages = vec![0u8; 64 << 20];
                        for page in pages.iter_mut().step_by(4096) {
                            *page = x as u8;
                        }
                        x ^= std::hint::black_box(&pages)[4096] as u64;
                    }
                    for _ in 0..1 << 20 {
                        x = std::hint::black_box(x.wrapping_mul(6364136223846793005) ^ 1);
                    }
                }
            });
        }
    });
    let ms = |blocks: u32| blocks as f64 * BLOCK as f64 * 1000. / rate as f64;
    let missing = meter.missing.load(Relaxed);
    println!(
        "{cores} busy cores: {missing} missing frames, device ran dry {} times, queue low mark {:.0} ms ({:.0} ms when calm), longest callback gap {:.1} ms, period {} frames",
        meter.dry.load(Relaxed),
        ms(meter.lowest.load(Relaxed)),
        ms(calm),
        gap.load(Relaxed) as f64 / 1000.,
        meter.period.load(Relaxed),
    );
    drop(stream);
    drop(control);
    worker.join().unwrap();
    assert_eq!(missing, 0, "output starved");
    assert_eq!(meter.dry.load(Relaxed), 0, "the device ran out");
    Ok(())
}

/// Include the compiler, renderer, safety queue and callback. Detect the
/// octave in the delivered waveform, without relying on an edit counter.
#[test]
#[ignore = "timing-sensitive, run alone in the optimized profile"]
fn pitch_edit_to_output() {
    const RATE: u32 = 48000;
    let mut song = Project::default();
    let cycle: Vec<_> = (0..240)
        .map(|i| [(TAU * i as f32 / 240.).sin() * 0.35; 2])
        .collect();
    song.samples
        .push(Sample::transient(cycle.repeat(180 * 200), RATE));
    let mut t = Track::new("sine", Sound::Audio);
    let mut c = Clip::new("take", 0., 300.);
    c.sample = Some(0);
    t.clips.push(c);
    song.tracks.push(t);
    let meter = Arc::new(Meter::default());
    meter.beat.store(100f32.to_bits(), Relaxed);
    meter.period.store(480, Relaxed);
    let (send, recv) = rtrb::RingBuffer::new(queue_capacity(RATE));
    let (control, worker) = live::launch(send, RATE, meter.clone()).unwrap();
    let submit = |p: &Project| {
        control
            .send(Command {
                project: p.clone(),
                generation: 0,
                epoch: 0,
                playing: true,
                beat: 100.,
                jump: false,
                exact_end: None,
                count: None,
            })
            .unwrap()
    };
    submit(&song);
    let start = Instant::now();
    while recv.slots() < queue_target(RATE, 480) {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(1));
    }
    let mut fill = device_writer(2, recv, meter.clone());
    let mut buf = [0f32; 960];
    let mut elapsed = None;
    let mut edit = None;
    let begin = Instant::now();
    for i in 0..300 {
        let deadline = begin + Duration::from_millis(i * 10);
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
        if i == 5 {
            song.tracks[0].clips[0].time.pitch = 12.;
            edit = Some(Instant::now());
            submit(&song);
        }
        fill(&mut buf);
        let crossings = buf
            .windows(3)
            .step_by(2)
            .filter(|s| s[0] <= 0. && s[2] > 0.)
            .count();
        if i < 5 {
            assert!(crossings <= 3);
        }
        if let Some(at) = edit
            && crossings >= 4
        {
            elapsed = Some(at.elapsed());
            break;
        }
    }
    drop(fill);
    drop(control);
    worker.join().unwrap();
    println!(
        "Octave detected at the simulated 10 ms callback after {:.2?}",
        elapsed.expect("pitch did not change")
    );
    assert_eq!(meter.missing.load(Relaxed), 0);
}
