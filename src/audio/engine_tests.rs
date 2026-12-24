use super::*;
fn song() -> Project {
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("Notes", 0., 2.);
    c.add(69, 0.25, 1., 0.8);
    t.clips.push(c);
    Project {
        bpm: 120.,
        tracks: vec![t],
        ..Project::default()
    }
}
#[test]
fn rendering_tracks_side_by_side_changes_nothing() {
    let mut p = Project::demo();
    let mut bus = Track::new("Bus", Sound::Pad);
    bus.bus = true;
    bus.space = 0.4;
    p.tracks.push(bus);
    let last = p.tracks.len() - 1;
    p.tracks[0].routing.output = Some(last);
    p.tracks[1].routing.sends[0] = (Some(last), 0.3);
    p.tracks[2].routing.duck = Some(0);
    p.tracks[2].routing.amount = 0.7;
    p.tracks[1].mute = true;
    p.tempo.push(TempoChange {
        beat: 1.,
        bpm: 90.,
        ramp: true,
    });
    let engine = || {
        let mut r = Renderer::new(&p, 48000, false);
        r.seek(0.5);
        r
    };
    let (mut alone, mut together) = (engine(), engine());
    for i in 0..40_000 {
        assert_eq!(alone.next(), together.next_offline(), "frame {i}");
    }
    assert!(alone.peaks[2][0] > 0. && alone.peaks[last][1] > 0.);
}
#[test]
fn ramp_swing_and_disabled() {
    let mut p = song();
    p.tempo.push(TempoChange {
        beat: 2.,
        bpm: 60.,
        ramp: true,
    });
    p.swing = 1.;
    p.tracks[0].swing = Some(0.);
    let mut r = Renderer::new(&p, 48000, true);
    let at = (p.clock().seconds(0.25) * 48000.).round() as u64;
    assert_eq!(r.tracks[0].1.events[0].start, at);
    for _ in 0..at {
        assert_eq!(r.next(), Some([0.; 2]))
    }
    assert!((0..32).any(|_| r.next() != Some([0.; 2])));
    let mut q = p.clone();
    q.tracks[0].swing = Some(1.);
    r.refresh(&p, &q);
    assert_eq!(
        r.tracks[0].1.events[0].start,
        Renderer::new(&q, 48000, true).tracks[0].1.events[0].start
    );
    q.tracks[0].disabled = true;
    q.tracks[0].solo = true;
    r.refresh(&p, &q);
    assert!(r.graph.is_empty());
    assert_eq!(r.next(), Some([0.; 2]));
}
#[test]
fn freeze_matches_before_fader() -> Result<()> {
    let mut p = song();
    p.tracks[0].fx.width = 0.4;
    p.tracks[0].pan = 0.5;
    let expected = render_range(&p, 0., 2., None, false, &|| false)?;
    let frames = render_track(&p, 0, &|| false)?;
    p.samples.push(Sample::from_frames(frames, 48000)?);
    p.tracks[0].frozen = Some(Frozen::single(0));
    let frozen = render_range(&p, 0., 2., None, false, &|| false)?;
    assert!(
        expected
            .iter()
            .flatten()
            .zip(frozen.iter().flatten())
            .all(|(x, y)| (x - y).abs() < 1e-6)
    );
    Ok(())
}
#[test]
fn sampler_pitch_loop_and_bend() -> Result<()> {
    let mut p = song();
    p.samples.push(Sample::from_frames(
        (0..480)
            .map(|i| [(TAU * i as f32 / 48.).sin(); 2])
            .collect(),
        48000,
    )?);
    p.tracks[0].sampler = Some(Box::new(Sampler {
        zones: vec![Zone {
            name: String::new(),
            sample: 0,
            root: 57,
            low: 0,
            high: 127,
            velocity_low: 0.,
            velocity_high: 1.,
            start: 0.,
            end: 0.,
            gain_db: 0.,
            pan: 0.,
            tune: 0.,
            looped: Some(LoopRegion {
                start: 0.,
                end: 0.01,
                crossfade: 0.,
            }),
        }],
        ..Sampler::default()
    }));
    let count = |p: &Project| -> Result<usize> {
        let x = render_range(p, 0.5, 0.6, None, false, &|| false)?;
        Ok(x.windows(2)
            .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
            .count())
    };
    assert!((99..=101).contains(&count(&p)?));
    let exp = &mut p.tracks[0].clips[0].notes[0].expression;
    exp.bend_to = 12.;
    assert!(count(&p)? > 110);
    Ok(())
}

#[test]
fn extended_automation_and_live_refresh() {
    use AutomationTarget::*;
    let mut p = song();
    let t = &mut p.tracks[0];
    t.fx.compressor = Some(Default::default());
    t.fx.echo = Some(Default::default());
    t.fx.reverb = Some(Default::default());
    t.fx.eq.push(Band {
        kind: BandKind::Peak,
        freq: 1200.,
        gain_db: 0.,
        q: 1.,
    });
    let mut live = Renderer::new(&p, 48000, true);
    let mut q = p.clone();
    for (target, value) in [
        (Width, 0.5),
        (HighPass, 120.),
        (CompThreshold, -30.),
        (EchoFeedback, 0.2),
        (ReverbDecay, 2.),
        (EqGain(0), 3.),
        (SendA, 0.5),
        (SendB, 0.7),
        (Pan, 0.5),
        (Drive, 0.1),
        (Volume, -4.),
        (Cutoff, 5000.),
        (Delay, 0.1),
        (Space, 0.2),
    ] {
        q.tracks[0]
            .automation
            .lane_mut(target)
            .points
            .push(AutomationPoint::new(0., value));
    }
    live.refresh(&p, &q);
    let mut fresh = Renderer::new(&q, 48000, true);
    for i in 0..12000 {
        let a = live.next();
        let b = fresh.next();
        if i > 500 {
            assert_eq!(a, b)
        }
    }
    let cfg = &live.tracks[0].1.strip.as_ref().unwrap().cfg;
    assert_eq!(cfg.width, 0.5);
    assert_eq!(cfg.high_pass, Some(120.));
    assert_eq!(cfg.eq[0].gain_db, 3.);
    assert_eq!(cfg.compressor.unwrap().threshold_db, -30.);
    assert_eq!(cfg.echo.unwrap().feedback, 0.2);
    assert_eq!(cfg.reverb.unwrap().decay, 2.);
}

#[test]
fn a_jump_leaves_every_tail_behind() {
    // One loud bar into echo and reverb on the track, a bus and the master.
    let wet = || ChannelFx {
        echo: Some(Default::default()),
        reverb: Some(crate::model::Reverb {
            decay: 8.,
            ..Default::default()
        }),
        limiter_db: Some(-1.),
        compressor: Some(Default::default()),
        ..Default::default()
    };
    let mut p = Project {
        bpm: 120.,
        ..Default::default()
    };
    let mut t = Track::new("Lead", Sound::Lead);
    (t.delay, t.space) = (0.6, 0.8);
    t.fx = wet();
    let mut c = Clip::new("Hit", 4., 28.);
    c.add(60, 0., 2., 1.);
    t.clips.push(c);
    let mut bus = Track::new("Room", Sound::Audio);
    bus.bus = true;
    (bus.delay, bus.space) = (0.6, 0.8);
    bus.fx = wet();
    t.routing.sends[0] = (Some(1), 0.8);
    p.tracks = vec![t, bus];
    p.master_fx = wet();
    p.validate().unwrap();
    let mut live = Renderer::new(&p, 48000, true);
    live.seek(4.);
    let peak = |r: &mut Renderer, n: usize| {
        (0..n).fold(0f32, |m, _| {
            let x = r.next().unwrap();
            m.max(x[0].abs()).max(x[1].abs())
        })
    };
    assert!(peak(&mut live, 60_000) > 0.1);
    assert!(peak(&mut live, 4_800) > 0.01, "the room rings");
    // Back to the silent bars before it.
    live.seek(0.);
    assert_eq!(peak(&mut live, 90_000), 0.);
    // And from there it plays as if for the first time.
    let mut fresh = Renderer::new(&p, 48000, true);
    fresh.seek(4.);
    live.seek(4.);
    for i in 0..90_000 {
        assert_eq!(live.next(), fresh.next(), "frame {i}");
    }
}
