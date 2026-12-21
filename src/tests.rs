//! Integration checks for project editing, audio rendering and file interchange.

use super::{
    audio::{self, Renderer},
    files, midi,
    model::*,
    producer::{Proposal, Request},
};
use anyhow::{Result, bail};
use std::{fs, io::Cursor};

fn song() -> Project {
    let mut t = Track::new("Bass", Sound::Bass);
    let mut c = Clip::new("Intro", 0., 4.);
    c.add(45, 0., 1., 0.8);
    t.clips.push(c);
    Project {
        tracks: vec![t],
        bpm: 120.,
        ..Project::default()
    }
}
#[test]
fn portable_versions_keep_classic_projects_compatible_and_protect_new_data() -> Result<()> {
    let mut p = song();
    let mut file = files::cloud_file(&p)?;
    assert_eq!(file["version"], 2);
    file["project"].as_object_mut().unwrap().remove("meter");
    assert_eq!(files::from_cloud(file)?.0, p);
    p.set_meter(1, Some(Signature::new(7, 8)))?;
    let file = files::cloud_file(&p)?;
    assert_eq!(file["version"], 3);
    assert_eq!(files::from_cloud(file)?.0, p);
    p.set_meter(1, Some(Signature::new(4, 4)))?;
    p.tracks[0]
        .automation
        .lane_mut(AutomationTarget::Pan)
        .points
        .push(AutomationPoint {
            beat: 1.,
            value: 0.25,
            ..Default::default()
        });
    assert_eq!(files::cloud_file(&p)?["version"], 3);
    p.tracks[0].automation.clear(AutomationTarget::Pan);
    let slot = serde_json::json!({
        "uid": "11111111111111111111111111111111",
        "name": "Piano",
        "instrument": true,
        "bypass": true,
        "settings": [[5, 0.75]]
    });
    p.tracks[0].inserts.push(serde_json::from_value(slot)?);
    let file = files::cloud_file(&p)?;
    assert_eq!(file["version"], 3);
    assert_eq!(files::from_cloud(file)?.0, p);
    Ok(())
}

#[test]
fn playback_and_export_match_and_ignore_transport_loop() -> Result<()> {
    let mut p = song();
    p.repeat = true;
    p.loop_end = 1.;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("mix.wav");
    audio::export(&p, &file)?;
    let mut reader = hound::WavReader::open(file)?;
    assert_eq!(reader.spec().sample_rate, 48000);
    assert_eq!(reader.duration(), 96000);
    let mut live = Renderer::new(&p, 48000, true);
    let mut samples = reader.samples::<i16>();
    let mut peak = 0;
    for _ in 0..24000 {
        for x in live.next().unwrap() {
            let sample = samples.next().unwrap()?;
            assert_eq!(sample, (x * 32767.).round() as i16);
            peak = peak.max(sample.abs())
        }
    }
    assert!(peak > 1000);
    assert!((0..500).any(|_| live.next().unwrap()[0].abs() > 0.01));
    Ok(())
}
#[test]
fn demo_is_finite_and_stereo_with_an_opt_in_mono_excerpt() -> Result<()> {
    let p = Project::demo();
    p.validate()?;
    let mut r = Renderer::new(&p, 24000, false);
    let mut stereo = false;
    while let Some([a, b]) = r.next() {
        assert!(a.abs() <= 1. && b.abs() <= 1.);
        stereo |= (a - b).abs() > 0.01;
    }
    assert!(stereo);
    let wav = audio::preview(&p, 0.)?;
    let reader = hound::WavReader::new(Cursor::new(wav))?;
    assert_eq!(reader.spec().channels, 1);
    assert_eq!(reader.duration(), 24000 * 12);
    assert!(audio::preview(&p, 1000.).is_err());
    Ok(())
}
#[test]
fn fader_edits_preserve_time_and_delay_tails() {
    let mut p = song();
    p.tracks[0].delay = 0.7;
    p.tracks[0].clips[0].notes[0].duration = 0.25;
    let mut reference = Renderer::new(&p, 48000, true);
    let mut live = Renderer::new(&p, 48000, true);
    for _ in 0..17500 {
        assert_eq!(live.next(), reference.next());
    }
    let mut q = p.clone();
    q.tracks[0].volume_db -= 6.;
    live.refresh(&p, &q);
    let mut peak = 0_f32;
    for _ in 0..4000 {
        let a = live.next().unwrap()[0];
        let b = reference.next().unwrap()[0];
        peak = peak.max(a.abs());
        assert!((a - b * audio::db(-6.)).abs() < 1e-5);
    }
    assert!(peak > 0.01);
    let mut edited = q.clone();
    edited.tracks[0].mute = true;
    live.refresh(&q, &edited);
    for _ in 0..192 {
        live.next();
    }
    assert_eq!(live.next(), Some([0.; 2]));
}
#[test]
fn live_solo_preserves_other_tails_and_wakes_held_notes() {
    let mut p = song();
    p.tracks[0].delay = 0.7;
    p.tracks[0].clips[0].notes[0].duration = 0.25;
    p.tracks[0].pan = -1.;
    let mut right = song().tracks.remove(0);
    right.pan = 1.;
    right.clips[0].notes[0].duration = 4.;
    p.tracks.push(right);
    let mut reference = Renderer::new(&p, 48000, true);
    let mut live = Renderer::new(&p, 48000, true);
    for _ in 0..17500 {
        reference.next();
        live.next();
    }
    let mut q = p.clone();
    q.tracks[0].solo = true;
    live.refresh(&p, &q);
    let mut echo = 0.0_f32;
    for i in 0..4000 {
        let [a, b] = live.next().unwrap();
        let expected = reference.next().unwrap();
        assert!((a - expected[0]).abs() < 1e-5);
        if i >= 192 {
            assert_eq!(b, 0.);
        }
        echo = echo.max(a.abs());
    }
    assert!(echo > 0.01);
    live.refresh(&q, &p);
    let mut peak = 0.0_f32;
    for i in 0..1000 {
        let b = live.next().unwrap()[1];
        let expected = reference.next().unwrap()[1];
        if i >= 192 {
            assert!((b - expected).abs() < 1e-5);
        }
        peak = peak.max(b.abs());
    }
    assert!(peak > 0.01);
}
#[test]
fn seeking_after_closed_hat_preserves_the_choke() {
    let mut kit = Track::new("Kit", Sound::Drums);
    let mut phrase = Clip::new("Hat test", 0., 4.);
    phrase.add(46, 0., 1., 0.8);
    phrase.add(42, 0.25, 0.25, 0.7);
    kit.clips.push(phrase);
    let p = Project {
        tracks: vec![kit],
        bpm: 120.,
        ..Project::default()
    };
    let mut continuous = Renderer::new(&p, 48000, false);
    let mut seek = Renderer::new(&p, 48000, false);
    for _ in 0..12000 {
        continuous.next();
    }
    seek.seek(0.5);
    for _ in 0..64 {
        continuous.next();
        seek.next();
    }
    for _ in 0..256 {
        let a = continuous.next().unwrap();
        let b = seek.next().unwrap();
        assert!((a[0] - b[0]).abs() < 0.000001);
    }
}
#[test]
fn live_faders_ramp_to_silence_without_a_step() {
    let p = song();
    let mut q = p.clone();
    q.tracks[0].volume_db = -60.;
    let mut r = Renderer::new(&p, 48000, true);
    for _ in 0..3840 {
        r.next();
    }
    r.refresh(&p, &q);
    let peaks: Vec<_> = (0..300).map(|_| r.next().unwrap()[0].abs()).collect();
    assert!(peaks[..100].iter().any(|v| *v > 0.01));
    assert!(peaks[192..].iter().all(|v| *v == 0.));
}
#[test]
fn snapshots_share_untouched_clips_and_isolate_edits() {
    let a = Project::demo();
    let mut b = a.clone();
    assert_eq!(a.tracks[0].clips.as_ptr(), b.tracks[0].clips.as_ptr());
    b.tracks[0].clips[0].notes[0].pitch += 1;
    assert_ne!(a, b);
    assert_eq!(
        a.tracks[0].clips[1].notes.as_ptr(),
        b.tracks[0].clips[1].notes.as_ptr()
    );
    assert_eq!(a.tracks[1].clips.as_ptr(), b.tracks[1].clips.as_ptr());
}
#[test]
fn transport_seek_solo_mute_and_pan() {
    let mut p = song();
    let mut silent = Track::new("Empty", Sound::Keys);
    silent.solo = true;
    p.tracks.push(silent);
    let mut r = Renderer::new(&p, 8000, false);
    assert!((0..4000).all(|_| r.next() == Some([0.; 2])));
    p.tracks[0].solo = true;
    p.tracks[0].pan = -1.;
    let mut r = Renderer::new(&p, 8000, false);
    r.seek(0.5);
    assert!((0..800).any(|_| r.next().unwrap()[0].abs() > 0.01));
    assert!((0..800).all(|_| r.next().unwrap()[1] == 0.));
    p.tracks[0].mute = true;
    let mut r = Renderer::new(&p, 8000, false);
    assert!((0..4000).all(|_| r.next() == Some([0.; 2])));
}
#[test]
fn portable_samples_survive_reopen_then_compact_on_removal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("mix.wav");
    audio::export(&song(), &file)?;
    let mut p = Project::default();
    files::add_audio(&mut p, &file, 2.)?;
    fs::remove_file(file)?;
    let save = dir.path().join("sample.vibe");
    files::save(&p, &save)?;
    let (mut p, old) = files::load(&save)?;
    assert!(!old);
    assert_eq!(p.samples.len(), 1);
    assert_eq!(p.samples[0].frames.len(), 96000);
    let mut r = Renderer::new(&p, 8000, false);
    assert!((0..8000).all(|_| r.next() == Some([0.; 2])));
    r.seek(2.1);
    assert!((0..1000).any(|_| r.next().unwrap()[0].abs() > 0.01));
    p.tracks.clear();
    files::compact(&mut p);
    files::save(&p, &save)?;
    assert!(files::load(&save)?.0.samples.is_empty());
    Ok(())
}
#[test]
fn failed_write_preserves_previous_session() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("before.vibe");
    let p = Project::demo();
    files::save(&p, &path)?;
    assert!(files::atomic(&path, |_| bail!("disk full")).is_err());
    assert_eq!(files::load(&path)?.0, p);
    let mut invalid = p.clone();
    invalid.bpm = 0.;
    assert!(files::save(&invalid, &path).is_err());
    assert_eq!(files::load(&path)?.0, p);
    Ok(())
}
#[test]
fn import_web_projects_as_copies_without_running_dsp() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.vibe");
    fs::write(
        &path,
        r#"{"format":"vibe-project","version":1,"project":{"name":"Old","bpm":108,"tracks":[{"kind":"instrument","name":"Piano","effects":[{"type":"custom","code":"throw 'oops'"}],"clips":[{"type":"midi","name":"C","start":0,"length":4,"notes":[{"pitch":60,"start":1,"duration":1,"velocity":0.8}]}]}],"annotations":[{"start":2,"kind":"lyric","text":"Love"}]},"samples":[]}"#,
    )?;
    let (p, legacy) = files::load(&path)?;
    assert!(legacy);
    assert_eq!(p.tracks[0].clips[0].notes[0].pitch, 60);
    assert!(p.cues[0].lyric);
    Ok(())
}
#[test]
fn midi_round_trip_tempo_tracks_and_drums() -> Result<()> {
    let p = Project::demo();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("demo.mid");
    midi::export(&p, &path)?;
    let bytes = fs::read(path)?;
    let mut q = Project::default();
    midi::import(&mut q, &bytes)?;
    assert_eq!(p.tracks.len(), q.tracks.len());
    assert!((p.bpm - q.bpm).abs() < 0.01);
    assert_eq!(q.tracks[2].sound, Sound::Drums);
    for (a, b) in p.tracks.iter().zip(q.tracks) {
        assert_eq!(
            a.clips.iter().map(|c| c.notes.len()).sum::<usize>(),
            b.clips[0].notes.len()
        )
    }
    let mut existing = song();
    midi::import(&mut existing, &bytes)?;
    assert_eq!(existing.bpm, 120.);
    Ok(())
}
#[test]
fn producer_edits_are_reviewable_and_undo_as_one() -> Result<()> {
    let p = song();
    let raw = r#"{"message":"Added the pickup","edits":[{"op":"track","sound":"drums","name":"Pocket"},{"op":"clip","track":1,"start":0,"name":"Beat","length":4,"notes":[{"pitch":36,"start":0,"duration":0.25,"velocity":1}]},{"op":"mix","track":0,"pan":-0.25}]}"#;
    let proposed = Proposal::parse(raw, &p, false)?;
    assert_eq!(proposed.changes.len(), 3);
    assert_eq!(p.tracks.len(), 1);
    let mut history = History::default();
    history.record(p.clone(), Selection::default(), false);
    let mut kept = proposed.project;
    assert!(
        history
            .step(&mut kept, Selection::default(), false)
            .is_some()
    );
    assert_eq!(kept, p);
    assert!(
        history
            .step(&mut kept, Selection::default(), true)
            .is_some()
    );
    assert_eq!(kept.tracks.len(), 2);
    assert!(Proposal::parse(raw, &p, true).is_err());
    assert!(Proposal::parse(&raw.replace("36", "132"), &p, false).is_err());
    assert!(Proposal::parse(&raw.replace("mix", "shell"), &p, false).is_err());
    Ok(())
}
#[test]
fn context_excludes_samples_and_local_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("music.wav");
    audio::export(&song(), &file)?;
    let mut p = Project::default();
    files::add_audio(&mut p, &file, 0.)?;
    let r = Request {
        project: p,
        track: 0,
        clip: Some(0),
        note: None,
        skills: Default::default(),
        beat: 0.,
        audio: false,
        ask: true,
        prompt: "How is it?".into(),
        history: vec![],
    };
    let text = r.prepare(None)?.combined();
    assert!(
        text.contains("No audio is attached")
            && !text.contains("samples")
            && !text.contains(&dir.path().to_string_lossy().to_string())
            // Instructions carry the skill library (~11 KB, ~3k tokens) so Producer can choose skills.
            && text.len() < 20000
    );
    Ok(())
}
#[test]
fn rejects_invalid_edits_and_clips() {
    for bpm in [f32::NAN, 0., 900.] {
        let p = Project { bpm, ..song() };
        assert!(p.validate().is_err());
    }
    let mut p = song();
    p.tracks[0].clips[0].sample = Some(0);
    assert!(p.validate().is_err());
    let mut p = song();
    p.loop_end = p.loop_start;
    assert!(p.validate().is_err());
}
#[test]
fn legacy_limits_missing_builtin_and_dynamic_drum_grid() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("web.vibe");
    fs::write(
        &path,
        r#"{"format":"vibe-project","version":1,"samples":[],"project":{"name":"Legacy","bpm":360,"loop":{"enabled":false,"start":8,"end":0},"tracks":[{"kind":"audio","name":"Samples","clips":[{"name":"Tape","start":0,"length":4,"type":"audio","sampleId":"builtin:noise"}]},{"kind":"drums","name":"Kit","pan":-2,"clips":[{"type":"midi","name":"Break","start":0,"length":4,"notes":[{"pitch":35,"start":0,"velocity":3},{"pitch":40,"start":1},{"pitch":51,"start":2},{"pitch":70,"start":3},{"pitch":47,"start":6},{"pitch":47,"start":-1},{"pitch":130,"start":0}]}]}]}}"#,
    )?;
    let (p, old) = files::load(&path)?;
    assert!(old);
    assert_eq!(p.bpm, 300.);
    assert_eq!(p.tracks[1].pan, -1.);
    assert!(p.cues[0].text.contains("Tape"));
    let copy = dir.path().join("copy.vibe");
    files::save(&p, &copy)?;
    let (q, _) = files::load(&copy)?;
    let c = &q.tracks[1].clips[0];
    assert_eq!(c.notes.len(), 4);
    let lanes = drum_rows(c);
    for note in &c.notes {
        assert!(lanes.iter().any(|r| r.0 == note.pitch))
    }
    Ok(())
}
#[test]
fn waveform_follows_transient_position_through_clip_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.wav");
    let mut w = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for i in 0..16000 {
        w.write_sample(if i == 9000 { 30000i16 } else { 0 })?
    }
    w.finalize()?;
    let mut p = Project {
        bpm: 120.,
        ..Project::default()
    };
    files::add_audio(&mut p, &path, 0.)?;
    let mut c = p.tracks[0].clips[0].clone();
    let view = |c: &Clip| audio::Recording::new(p.samples[0].clone(), c);
    assert!(view(&c).peak(1., 1.5, 2.) > 0.8);
    c.length = 2.;
    assert_eq!(view(&c).peak(0., 1., 1.), 0.);
    c.offset = 1.;
    assert!(view(&c).peak(0., 0.25, 1.) > 0.8);
    c.offset = 0.;
    c.reverse = true;
    assert!(view(&c).peak(0.75, 1., 1.) > 0.8);
    c.reverse = false;
    c.semitones = 12.;
    assert!(view(&c).peak(0.5, 0.7, 1.) > 0.8);
    c.repeat = true;
    assert!(view(&c).peak(1.5, 1.7, 2.) > 0.8);
    Ok(())
}
#[test]
fn same_name_and_count_proposals_identify_the_position() -> Result<()> {
    let mut p = song();
    let mut second = p.tracks[0].clips[0].clone();
    second.start = 4.;
    p.tracks[0].clips.push(second);
    let body = r#"{"message":"Voicing","edits":[{"op":"notes","track":0,"clip":1,"notes":[{"pitch":51,"start":0,"duration":1,"velocity":0.8}]}]}"#;
    let preview = Proposal::parse(body, &p, false)?;
    assert!(
        preview.changes[0].contains("Bass / Intro · bars 2–2"),
        "{:?}",
        preview.changes
    );
    assert_eq!(p.tracks[0].clips[1].notes[0].pitch, 45);
    assert_eq!(preview.project.tracks[0].clips[1].notes[0].pitch, 51);
    drop(preview);
    assert_eq!(p.tracks[0].clips[1].notes[0].pitch, 45);
    Ok(())
}
#[test]
fn duplicate_refuses_overlap_then_undo_restores_free_copy() {
    use crate::studio::{Action, Studio};
    use eframe::{App, egui::*};
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut frame = eframe::Frame::_new_kittest();
    let mut tick = |s: &mut Studio, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
                modifiers: Modifiers::COMMAND,
                events,
                ..Default::default()
            },
            |ctx| s.update(ctx, &mut frame),
        );
    };
    let key = |pressed| {
        vec![Event::Key {
            key: Key::D,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]
    };
    let baseline = s.project.clone();
    s.select(0, Some(0));
    tick(&mut s, key(true));
    tick(&mut s, key(false));
    assert_eq!(s.project, baseline);
    assert_eq!(s.clip, Some(0));
    assert!(s.status.contains("occupied"));
    assert!(!s.project.tracks[0].fits(7., 2., Some(0)));
    assert!(s.project.tracks[0].fits(0., 8., Some(0)));
    let overlapping_clip = r#"{"message":"Hidden","edits":[{"op":"clip","name":"Layer","track":0,"start":8,"length":8,"notes":[]}]}"#;
    assert!(Proposal::parse(overlapping_clip, &s.project, false).is_err());
    s.select(0, Some(3));
    tick(&mut s, key(true));
    tick(&mut s, key(false));
    assert_eq!(s.clip, Some(4));
    assert_eq!(s.selected().unwrap().start, 32.);
    assert_ne!(s.selected().unwrap().id.0, baseline.tracks[0].clips[3].id.0);
    assert_eq!(
        s.selected().unwrap().notes,
        baseline.tracks[0].clips[3].notes
    );
    s.queue(Action::Undo);
    tick(&mut s, vec![]);
    assert_eq!(s.project, baseline);
    assert_eq!(s.clip, Some(3));
    s.queue(Action::Redo);
    tick(&mut s, vec![]);
    assert_eq!(s.clip, Some(4));
}
#[test]
fn scrolling_tracks_preserves_the_bar_ruler_and_cues() {
    use crate::studio::Studio;
    use eframe::{App, egui::*};
    let ctx = Context::default();
    let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut frame = eframe::Frame::_new_kittest();
    for i in 5..48 {
        studio
            .project
            .tracks
            .push(Track::new(&format!("Voice {i}"), Sound::Lead));
    }
    let mut time = 0.;
    let mut tick = |events| {
        time += 1. / 60.;
        ctx.run(
            RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
                events,
                ..Default::default()
            },
            |ctx| studio.update(ctx, &mut frame),
        )
    };
    let find = |ui: &FullOutput, name: &str| {
        ui.shapes.iter().find_map(|s| match &s.shape {
            // The mixer also contains the same track names in its lower dock.
            Shape::Text(t) if t.galley.text() == name && t.pos.y < 540. && t.pos.x < 300. => {
                Some(t.pos)
            }
            _ => None,
        })
    };
    for _ in 0..3 {
        let _ = tick(vec![]);
    }
    let pos = pos2(380., 300.);
    let start = tick(vec![Event::PointerMoved(pos)]);
    for _ in 0..8 {
        let _ = tick(vec![
            Event::PointerMoved(pos),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -150.),
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    let scrolled = tick(vec![]);
    assert!(find(&start, "Voice 5").is_some() && find(&scrolled, "Voice 5").is_none());
    for label in ["48  TRACKS", "Intro", "1"] {
        let y = find(&start, label).unwrap().y;
        assert!((find(&scrolled, label).unwrap().y - y).abs() < 1.);
    }
}
#[test]
fn native_ui_switches_editors_and_toggles_mute() {
    use crate::studio::{Dock, Studio};
    use eframe::{App, egui::*};
    let ctx = Context::default();
    let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut frame = eframe::Frame::_new_kittest();
    let tick = |studio: &mut Studio, frame: &mut eframe::Frame, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
                events,
                ..Default::default()
            },
            |ctx| studio.update(ctx, frame),
        )
    };
    for _ in 0..3 {
        let _ = tick(&mut studio, &mut frame, vec![]);
    }
    let out = tick(&mut studio, &mut frame, vec![]);
    let label = |text: &str| {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == text => {
                    Some(t.galley.mesh_bounds.center() + t.pos.to_vec2())
                }
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("Missing {text}"))
    };
    let mut click = |studio: &mut Studio, pos| {
        for pressed in [true, false] {
            let _ = tick(
                studio,
                &mut frame,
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
        let _ = tick(studio, &mut frame, vec![]);
    };
    click(&mut studio, label("M"));
    assert!(studio.project.tracks[0].mute);
    click(&mut studio, pos2(365., label("Velvet keys").y));
    assert!(studio.dock == Dock::Editor && studio.track == 0);
    click(&mut studio, pos2(300., label("Lo-fi kit").y));
    assert!(studio.dock == Dock::Editor && studio.track == 2);
    click(&mut studio, label("Mixer"));
    assert!(studio.dock == Dock::Mixer);
}

#[test]
fn identities_survive_edits_undo_and_disk() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("song.vibe");
    let mut p = song();
    let ids = |p: &Project| (p.tracks[0].channel_id(), p.tracks[0].clips[0].id.0);
    let original = ids(&p);
    let mut h = History::default();
    h.record(p.clone(), Selection::default(), false);
    p.tracks[0].clips[0].start = 1.;
    assert_eq!(ids(&p), original);
    h.step(&mut p, Selection::default(), false).unwrap();
    files::save(&p, &path)?;
    assert_eq!(ids(&files::load(&path)?.0), original);
    let copy = p.tracks[0].duplicate_channel();
    assert_ne!(copy.channel_id(), original.0);
    assert_ne!(copy.clips[0].id.0, original.1);
    let mut doc = files::cloud_file(&p)?;
    let t = &mut doc["project"]["tracks"][0];
    assert_eq!(t["id"], format!("{:016x}", original.0));
    t.as_object_mut().unwrap().remove("id");
    t["clips"][0].as_object_mut().unwrap().remove("id");
    fs::write(&path, serde_json::to_vec(&doc)?)?;
    let old = ids(&files::load(&path)?.0);
    assert_ne!(old.0, 0);
    assert_ne!(old.1, 0);
    assert_eq!(old, ids(&files::load(&path)?.0));
    Ok(())
}
