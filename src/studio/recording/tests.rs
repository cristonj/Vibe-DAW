//! Check recording state and take handling without a live input device.

use super::*;
use eframe::App;

fn studio(ctx: &Context) -> Studio {
    Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()))
}

fn tick(s: &mut Studio, ctx: &Context, scale: f32, events: Vec<Event>) -> FullOutput {
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    ctx.run(raw, |ctx| s.update(ctx, &mut eframe::Frame::_new_kittest()))
}

fn ink(out: &FullOutput, text: &str) -> Rect {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing visible label {text:?}"))
}

fn sample() -> Result<Take> {
    let mut bytes = Vec::new();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::new(std::io::Cursor::new(&mut bytes), spec)?;
    for n in 0..48_000 {
        wav.write_sample(if n == 12 { 1_i32 << 22 } else { 0 })?;
    }
    wav.finalize()?;
    let sample = files::Sample::decode(bytes, 48_000)?;
    Ok(Take {
        samples: vec![sample],
        notice: None,
    })
}

/// The middle of a label's capitals, the line that a row shares.
fn caps(out: &FullOutput, caption: &str) -> f32 {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == caption => Some(cap_center(t)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("No visible {caption:?}"))
}

#[test]
fn stopped_take_is_portable_editable_and_one_undo() -> Result<()> {
    for mut project in [Project::default(), Project::demo()] {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        project.bpm = 120.;
        project.repeat = true;
        project.loop_end = 6.;
        s.reset(project.clone(), None);
        s.recording.example();
        s.recording.start = 5.5;
        let (capture, tx) = Capture::simulated();
        s.recording.live = Some(capture);
        tick(&mut s, &ctx, 1., vec![]);
        assert_eq!(s.beat, 7.5);
        s.finish_input(true, true);
        tx.send(Ok(Some(sample()?))).unwrap();
        tick(&mut s, &ctx, 1., vec![]);
        assert!(!s.recording.open && s.dirty && s.history.can_undo());
        assert!(!s.project.repeat);
        assert_eq!(s.project.loop_end, 6.);
        assert_eq!(s.beat, 5.5);
        assert_eq!(s.track, project.tracks.len());
        assert!(s.dock == Dock::Editor);
        let clip = s.selected().unwrap();
        assert_eq!((clip.start, clip.length, clip.sample), (5.5, 2., Some(0)));
        assert_eq!(s.project.samples[0].frames[12], [0.5; 2]);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("take.vibe");
        files::save(&s.project, &path)?;
        let restored = files::load(&path)?.0;
        assert_eq!(restored.samples[0].frames, s.project.samples[0].frames);
        assert_eq!(restored.tracks, s.project.tracks);
        s.perform(Action::Undo)?;
        assert_eq!(s.project, project);
        assert!(!s.dirty);
        s.perform(Action::Redo)?;
        assert_eq!(s.project.samples[0].frames.len(), 48_000);
    }
    Ok(())
}

#[test]
fn escape_keeps_audio_and_discard_leaves_project_alone() -> Result<()> {
    let ctx = Context::default();
    let mut s = studio(&ctx);
    s.recording.example();
    let (capture, tx) = Capture::simulated();
    s.recording.live = Some(capture);
    for _ in 0..3 {
        tick(&mut s, &ctx, 1., vec![]);
    }
    let out = tick(&mut s, &ctx, 1., vec![]);
    assert!(ink(&out, "Stop & keep").left() > ink(&out, "Discard").right());
    let key = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    tick(&mut s, &ctx, 1., vec![key]);
    assert!(s.recording.live.as_ref().unwrap().finishing());
    assert!(s.recording.close_after);
    tx.send(Ok(Some(sample()?))).unwrap();
    tick(&mut s, &ctx, 1., vec![]);
    assert_eq!(s.project.samples.len(), 1);
    s.reset(Project::default(), None);
    s.recording.example();
    let (capture, tx) = Capture::simulated();
    s.recording.live = Some(capture);
    // A limit reached just before the UI click may already be decoding.
    s.finish_input(false, true);
    tx.send(Ok(Some(sample()?))).unwrap();
    tick(&mut s, &ctx, 1., vec![]);
    assert!(!s.recording.open && !s.dirty && !s.history.can_undo());
    assert!(s.project.samples.is_empty());
    Ok(())
}

#[test]
fn record_setup_ink_and_gutters_fit_at_desktop_scales() {
    for scale in [1., 1.25, 1.5, 2.] {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.recording.example();
        for _ in 0..3 {
            tick(&mut s, &ctx, scale, vec![]);
        }
        let out = tick(&mut s, &ctx, scale, vec![]);
        let row = |items: &[&str]| {
            let mut end = 0.;
            let center = caps(&out, items[0]);
            for caption in items {
                let r = ink(&out, caption);
                assert!(r.left() > end && r.right() < 1000., "{caption:?} {r:?}");
                assert!(
                    (caps(&out, caption) - center).abs() * scale <= 1.1,
                    "{caption:?} at {scale}×"
                );
                end = r.right();
            }
        };
        row(&["Start   1.1.1", "Record audio"]);
        row(&["Studio microphone", "Rescan"]);
        row(&["Input 1 (mono)", "into", "New audio track"]);
        row(&["Cancel", "Check levels"]);
        let pos = ink(&out, "Input 1 (mono)").center();
        for pressed in [true, false] {
            tick(
                &mut s,
                &ctx,
                scale,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        let menu = tick(&mut s, &ctx, scale, vec![]);
        let stereo = ink(&menu, "Inputs 1 + 2 (stereo)");
        assert!(stereo.bottom() < 680. && stereo.top() > pos.y);
        assert!(s.recording.live.is_none());
    }
}

#[test]
fn record_follows_the_selected_track_and_what_is_plugged_in() {
    let ctx = Context::default();
    let mut s = studio(&ctx);
    s.reset(Project::demo(), None);
    s.select(0, None);
    let press = |s: &mut Studio, at: Pos2| {
        for pressed in [true, false] {
            tick(
                s,
                &ctx,
                1.,
                vec![
                    Event::PointerMoved(at),
                    Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        tick(s, &ctx, 1., vec![]);
        tick(s, &ctx, 1., vec![])
    };
    // Both windows lead to each other.
    s.open_recording();
    tick(&mut s, &ctx, 1., vec![]);
    let out = tick(&mut s, &ctx, 1., vec![]);
    ink(&out, "Record audio");
    let out = press(&mut s, ink(&out, "MIDI keyboard").center());
    ink(&out, "Record notes");
    ink(&out, "USB piano");
    let out = press(&mut s, ink(&out, "Microphone or instrument").center());
    ink(&out, "Record audio");
    press(&mut s, ink(&out, "Cancel").center());
    assert!(!s.recording.open);
    // An audio track can't play notes. The first instrument takes them.
    s.project
        .tracks
        .insert(0, Track::new("Voice", Sound::Audio));
    s.select(0, None);
    assert!(!s.plays_notes());
    s.open_midi();
    assert_eq!(s.track, 1);
    // An empty song gets something to play.
    s.recording.open = false;
    s.reset(Project::default(), None);
    s.open_midi();
    assert!(s.plays_notes() && s.recording.open && s.error.is_none());
}

#[test]
fn takes_are_numbered_after_their_track() -> Result<()> {
    let mut s = studio(&Context::default());
    let mut vocals = Track::new("Vocals", Sound::Audio);
    let mut guide = Clip::new("Guide", 0., 1.);
    guide.sample = Some(0);
    vocals.clips.push(guide);
    s.reset(
        Project {
            tracks: vec![vocals],
            samples: sample()?.samples,
            ..Default::default()
        },
        None,
    );
    let record = |s: &mut Studio, beat: f32| -> Result<()> {
        s.seek(beat);
        s.recording.plan.target = Some(0);
        s.insert_take(sample()?, beat);
        s.project.validate()
    };
    for n in 1..=3 {
        record(&mut s, 10. * n as f32)?;
        assert_eq!(
            s.project.tracks[0].clips[n].name,
            format!("Vocals · take {n}")
        );
    }
    s.project.tracks[0].clips.remove(2);
    record(&mut s, 20.)?;
    assert_eq!(s.project.tracks[0].clips[3].name, "Vocals · take 4");
    // Something is already there, so the take says where it went.
    record(&mut s, 20.)?;
    assert_eq!(s.project.tracks[1].name, "Vocals 2");
    assert_eq!(s.project.tracks[1].clips[0].name, "Vocals · take 5");
    assert!(
        s.status
            .starts_with("No room on Vocals there. Recorded on Vocals 2")
    );
    s.recording.plan.target = None;
    let beat = s.beat;
    s.insert_take(sample()?, beat);
    assert_eq!(s.project.tracks[2].name, "Take 01");
    s.project.tracks[0].name = "é".repeat(127);
    record(&mut s, 60.)?;
    Ok(())
}

fn keyed(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn the_first_take_asks_and_later_ones_start_at_once() {
    let ctx = Context::default();
    let mut s = studio(&ctx);
    s.reset(Project::demo(), None);
    s.select(0, None);
    s.record_now();
    for _ in 0..3 {
        tick(&mut s, &ctx, 1., vec![]);
    }
    let out = tick(&mut s, &ctx, 1., vec![]);
    ink(&out, "Record audio");
    ink(
        &out,
        "Next time Record starts right away. Right-click it for these options.",
    );
    s.recording.plan.count = 2;
    s.recording.backing = false;
    s.remember_recording();
    s.recording.close();
    let kept = s.producer.studio_prefs().record;
    assert!(kept.sound && kept.count == 2 && !kept.backing);
    // No options now. A microphone that will not open brings them back, and says why.
    s.begin_recording(false, false);
    assert!(!s.recording.direct && s.recording.plan.count == 2 && !s.recording.backing);
    s.recording.close();
    s.record_now();
    assert_eq!(s.recording.notice.as_deref(), Some("Input unavailable."));
    assert!(s.recording.open && !s.recording.direct);
    s.recording.close();
    // With the choice off, the options always come first.
    let mut prefs = s.producer.studio_prefs();
    prefs.record.direct = false;
    s.producer.set_studio_prefs(prefs);
    s.record_now();
    assert!(s.recording.open && s.recording.notice.is_none());
}

#[test]
fn a_take_that_joins_the_song_lets_it_play_on_when_record_is_pressed_again() -> Result<()> {
    for (key, plays) in [(Key::R, true), (Key::Space, false)] {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.reset(Project::demo(), None);
        s.recording.example();
        let (capture, tx) = Capture::simulated();
        s.recording.live = Some(capture);
        (s.recording.direct, s.recording.joined, s.playing) = (true, true, true);
        s.recording.start = 6.;
        for _ in 0..3 {
            tick(&mut s, &ctx, 1., vec![]);
        }
        let out = tick(&mut s, &ctx, 1., vec![]);
        ink(&out, "Recording");
        ink(&out, "Stop & keep");
        assert!(s.playing);
        tick(&mut s, &ctx, 1., vec![keyed(key)]);
        assert!(s.recording.live.as_ref().unwrap().finishing());
        assert_eq!(s.playing, plays);
        tx.send(Ok(Some(sample()?))).unwrap();
        tick(&mut s, &ctx, 1., vec![]);
        assert!(!s.recording.open);
        assert_eq!(s.project.tracks.last().unwrap().clips[0].start, 6.);
        assert_eq!(s.playing, plays);
    }
    Ok(())
}

#[test]
fn inputs_recorded_together_land_on_their_own_tracks_at_one_place() -> Result<()> {
    let mut s = studio(&Context::default());
    s.reset(
        Project {
            tracks: vec![Track::new("Vocals", Sound::Audio)],
            ..Default::default()
        },
        None,
    );
    s.recording.plan.target = Some(0);
    let mut take = sample()?;
    take.samples.push(take.samples[0].clone());
    s.insert_take(take, 4.);
    let starts = s.project.tracks.iter().map(|t| t.clips[0].start);
    assert_eq!(starts.collect::<Vec<_>>(), [4., 4.]);
    assert_eq!(s.project.tracks[0].name, "Vocals");
    assert_eq!(s.project.samples.len(), 2);
    s.project.validate()
}

#[test]
fn both_pages_keep_the_tabs_and_count_in_where_they_are() {
    let ctx = Context::default();
    let mut s = studio(&ctx);
    s.reset(Project::demo(), None);
    let mut spots = vec![];
    for notes in [false, true] {
        s.begin_recording(notes, false);
        for _ in 0..3 {
            tick(&mut s, &ctx, 1., vec![]);
        }
        let out = tick(&mut s, &ctx, 1., vec![]);
        spots.push(
            ["MIDI keyboard", "Count-in", "Cancel"].map(|name| ink(&out, name).center().y.round()),
        );
        s.recording.open = false;
        s.recording.midi = Default::default();
    }
    assert_eq!(spots[0], spots[1]);
}
