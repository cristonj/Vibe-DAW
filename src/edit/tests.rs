use super::*;

#[test]
fn split_curves_preserve_seam() -> Result<()> {
    let mut p = song();
    let c = &mut p.tracks[0].clips[0];
    c.notes[0].expression.bend_to = 3.;
    for beat in [0., 3.] {
        c.controls.push(ControlPoint {
            control: Control::Expression,
            beat,
            value: beat / 3.,
            glide: true,
        });
    }
    split_clips(&mut p, &[(0, 0)], false, &[1., 2.])?;
    let pieces = &p.tracks[0].clips;
    for pair in pieces.windows(2) {
        assert_eq!(
            pair[0].notes[0].expression.bend_to,
            pair[1].notes[0].expression.bend_from
        );
        assert_eq!(
            pair[0].controls.last().unwrap().value,
            pair[1].controls[0].value
        );
    }
    p.validate()
}

#[test]
fn routed_tracks_and_meter_sections() -> Result<()> {
    let mut p = song();
    let mut bus = Track::new("Bus", Sound::Audio);
    bus.bus = true;
    p.tracks.push(bus);
    p.tracks[0].routing.output = Some(1);
    duplicate_tracks(&mut p, &[0, 1], true)?;
    assert_eq!(p.tracks[2].routing.output, Some(3));
    delete_tracks(&mut p, &[1])?;
    assert_eq!(p.tracks[0].routing.output, None);
    assert_eq!(p.tracks[1].routing.output, Some(2));
    p.set_meter(2, Some(Signature::new(3, 4)))?;
    let section = cut_section(&mut p, &[], 0., 4., true)?;
    assert_eq!(p.meter.signature_at(0.).numerator, 3);
    paste_section(&mut p, &[], 0., &section, true)?;
    assert_eq!(p.meter.signature_at(0.).numerator, 4);
    assert_eq!(p.meter.signature_at(4.).numerator, 3);
    p.validate()
}

#[test]
fn controller_and_lane_ranges() -> Result<()> {
    let mut p = song();
    let t = AutomationTarget::Volume;
    write_lane(&mut p, 0, t, &[AutomationPoint::new(1., -8.)])?;
    duplicate_tracks(&mut p, &[0], false)?;
    transform_lane(
        &mut p,
        0,
        1,
        t,
        LaneTransform {
            range: 0.0..2.,
            at: 4.,
            time_scale: 2.,
            value_scale: 0.5,
            offset: 1.,
            copy: false,
        },
    )?;
    assert!(p.tracks[0].automation.is_empty());
    assert_eq!(p.tracks[1].automation.read(t, 6.), Some(-3.));
    edit_lane(&mut p, 1, t, Some(true))?;
    assert_eq!(p.tracks[1].automation.read(t, 6.), None);
    edit_lane(&mut p, 1, t, None)?;
    p.validate()
}
fn song() -> Project {
    let mut p = Project {
        bpm: 120.,
        ..Default::default()
    };
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("Part", 0., 4.);
    c.add(60, 0., 3., 0.8);
    c.add(64, 2., 1., 0.6);
    t.clips.push(c);
    p.tracks.push(t);
    p.validate().unwrap();
    p
}
fn audio_song() -> Result<Project> {
    let mut p = song();
    bounce(&mut p, &[0], "Vocal", 0., vec![[0.1; 2]; 96000])?;
    p.validate()?;
    Ok(p)
}
#[test]
fn split_and_link() -> Result<()> {
    let mut p = song();
    let ids = [(0, 0)];
    split_clips(&mut p, &ids, false, &[2.])?;
    assert_eq!(p.tracks[0].clips[1].notes[0].duration, 1.);
    let pair = [(0, 0), (0, 1)];
    link(&mut p, &pair)?;
    let old = p.clone();
    p.tracks[0].clips[0].notes[0].pitch = 63;
    sync_links(&old, &mut p);
    assert_eq!(p.tracks[0].clips[1].notes[0].pitch, 63);
    make_unique(&mut p, &pair)?;
    group(&mut p, &pair, true)?;
    move_clips(&mut p, &ids, true, 0, 4., true)?;
    assert_eq!(p.tracks[0].clips.len(), 4);
    delete_clips(&mut p, &[(0, 2)], true)?;
    glue(&mut p, &pair, None)?;
    assert_eq!(p.tracks[0].clips[0].length, 4.);
    p.validate()
}
#[test]
fn warp_split_and_takes() -> Result<()> {
    let mut p = audio_song()?;
    let id = (1, 0);
    fit_beats(&mut p, &[id], 8.)?;
    warp_marker(
        &mut p,
        id,
        None,
        Some(WarpMarker {
            source: 0.75,
            beat: 4.,
        }),
    )?;
    split_clips(&mut p, &[id], false, &[2.])?;
    assert_eq!(p.tracks[1].clips[1].offset, 0.375);
    assert_eq!(p.tracks[1].clips[1].time.markers[0].beat, -2.);
    glue(&mut p, &[id, (1, 1)], None)?;
    quantize_attacks(&mut p, &[id], &[1.1, 3.2], 1., 1., 0.)?;
    move_clips(&mut p, &[id], false, 1, 8., true)?;
    collect_takes(&mut p, &[id, (1, 1)])?;
    edit_take(&mut p, id, 0, Some(4))?;
    comp(&mut p, id, 0, 2., 6.)?;
    assert_eq!(p.tracks[1].clips.len(), 3);
    flatten(&mut p, &[id])?;
    p.validate()
}
#[test]
fn arrangement_and_lanes() -> Result<()> {
    let mut p = song();
    let target = AutomationTarget::Pan;
    write_lane(
        &mut p,
        0,
        target,
        &[
            AutomationPoint::new(0., 0.),
            AutomationPoint::new(1., 0.25),
            AutomationPoint::new(2., 0.5),
        ],
    )?;
    thin_lane(&mut p, 0, target, 0.001)?;
    assert_eq!(p.tracks[0].automation.lane(target).unwrap().points.len(), 2);
    tempo(&mut p, 2., Some(140.), true, false)?;
    key(&mut p, 2., Some("A minor"))?;
    edit_cue(&mut p, None, Some(Cue::new(2., "Verse", false)))?;
    duplicate_section(&mut p, &[], 0., 4., true)?;
    assert_eq!(p.cues[1].start, 6.);
    assert!(p.keys.iter().any(|q| q.beat == 6. && q.key == "A minor"));
    ripple_bars(&mut p, 1, 1)?;
    assert_eq!(p.tempo[0].beat, 6.);
    ripple_bars(&mut p, 1, -1)?;
    duplicate_tracks(&mut p, &[0], false)?;
    reorder_tracks(&mut p, &[1, 0])?;
    delete_tracks(&mut p, &[0])?;
    assert_eq!(p.tracks[0].clips.len(), 2);
    p.validate()
}
#[test]
fn sampler_and_print() -> Result<()> {
    let mut p = audio_song()?;
    sampler(&mut p, 0, "Layers", &[(0, 60), (0, 60), (0, 72)])?;
    let z = &p.tracks[0].sampler.as_ref().unwrap().zones;
    assert_eq!(z[2].low, 67);
    assert_eq!(z[1].velocity_low, 0.5);
    slice_sampler(&mut p, (1, 0), Slices::Grid(1.))?;
    assert_eq!(p.tracks[2].clips[0].notes.len(), 4);
    freeze(&mut p, 0, vec![[0.; 2]; 4800])?;
    unfreeze(&mut p, 0)?;
    resize_clips(&mut p, &[(1, 0)], false, false, 4.)?;
    assert!(problems(&p).iter().any(|x| x.contains("mismatch")));
    // However often it happens, one kind of slip is one line.
    let mut p = Project::demo();
    p.key = "C major".into();
    let repeat = p.tracks[1].clips[0].clone();
    p.tracks[1].clips.extend(vec![repeat; 9]);
    let label = format!("Track 2 ({})", p.tracks[1].name);
    let about = problems(&p).into_iter().filter(|x| x.starts_with(&label));
    assert_eq!(about.count(), 2);
    p.validate()
}
#[test]
fn lyric_clock() -> Result<()> {
    let mut p = song();
    tempo(&mut p, 4., Some(90.), true, false)?;
    lyrics::paste_lines(&mut p, "Hello world", 1, 1)?;
    lyrics::split_line(&mut p, 0, true)?;
    assert!(p.cues[0].words[1].joined);
    lyrics::split_line(&mut p, 0, false)?;
    lyrics::spread(&mut p, 0, 4., 0.25)?;
    lyrics::melody(&mut p, 0, (0, 0))?;
    let lrc = lyrics::export_lrc(&p, true);
    let srt = lyrics::export_srt(&p);
    lyrics::import_lrc(&mut p, &lrc)?;
    lyrics::import_srt(&mut p, &srt)?;
    assert_eq!(p.cues[1].text, "Hello world");
    assert!((p.cues[1].words[1].start - 2.).abs() < 0.002);
    assert_eq!(p.cues[2].text, "Hello world");
    p.validate()
}
#[test]
fn performance_file() -> Result<()> {
    let mut p = song();
    let ids = [(0, 0)];
    humanize(&mut p, &ids, 0.01, 0.05, 123)?;
    quantize(&mut p, &ids, 0.25, 1., true, 0.)?;
    transpose(&mut p, &ids, 1, true)?;
    velocity(&mut p, &ids, Velocity::Ramp(0.5, 1.))?;
    note_length(&mut p, &ids, Length::Legato)?;
    extract_groove(&mut p, ids[0], "Pulse", 0.25)?;
    apply_groove(&mut p, &ids, "Pulse", 0.5)?;
    for control in [
        Control::Modulation,
        Control::Pressure,
        Control::Sustain,
        Control::PitchBend,
        Control::Cc(7),
    ] {
        controls(
            &mut p,
            &ids,
            control,
            0.,
            4.,
            &[ControlPoint {
                control,
                beat: 1.,
                value: 0.25,
                glide: false,
            }],
        )?;
    }
    expression(
        &mut p,
        ids[0],
        &[1],
        Expression {
            bend_to: 2.,
            pressure: 0.5,
            ..Default::default()
        },
    )?;
    tempo(&mut p, 2., Some(90.), false, false)?;
    key(&mut p, 2., Some("D minor"))?;
    edit_cue(&mut p, None, Some(Cue::new(1., "Song", true)))?;
    p.validate()?;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("test.mid");
    crate::midi::export(&p, &file)?;
    let mut q = Project::default();
    crate::midi::import(&mut q, &std::fs::read(file)?)?;
    assert_eq!(q.cues[0].text, "Song");
    assert_eq!(q.keys[0].key, "D minor");
    assert_eq!(q.tempo[0].beat, 2.);
    assert!(q.tracks.iter().any(|t| t.clips[0].controls.len() >= 5));
    q.validate()
}
#[test]
fn a_master_fade_follows_the_song_and_leaves_old_files_alone() -> Result<()> {
    let mut p = song();
    assert!(!serde_json::to_string(&p)?.contains("master_automation"));
    p.tracks[0].clips[0].length = 4.;
    let mut far = Clip::new("End", 28., 4.);
    far.add(60, 0., 4., 0.8);
    p.tracks[0].clips.push(far);
    let volume = AutomationTarget::Volume;
    assert_eq!(fade_out(&mut p, 4)?, "The master fades out from bar 5 to 8");
    let beats = |p: &Project| -> Vec<f32> {
        let lane = p.master_automation.lane(volume).unwrap();
        lane.points.iter().map(|x| x.beat).collect()
    };
    assert_eq!(beats(&p), [16., 32.]);
    // Asking again replaces the fade.
    fade_out(&mut p, 2)?;
    assert_eq!(beats(&p), [16., 24., 32.]);
    // Two bars go from the middle, and the fade moves with the ending.
    let all: Vec<_> = (0..p.tracks.len()).collect();
    delete_section(&mut p, &all, 4., 12., true)?;
    assert_eq!(beats(&p), [8., 16., 24.]);
    assert!(
        write_lane(
            &mut p,
            MASTER,
            AutomationTarget::Pan,
            &[AutomationPoint::new(0., 0.)]
        )
        .is_err()
    );
    edit_lane(&mut p, MASTER, volume, None)?;
    assert!(p.master_automation.is_empty());
    Ok(())
}
