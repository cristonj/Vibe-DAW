//! Repeatable release-mode CPU benchmark. Run alone with --ignored --nocapture.
use crate::{
    audio::Renderer,
    model::*,
    studio::{Dock, Studio},
};
use eframe::{App, egui::*};
use std::{hint::black_box, time::Instant};

pub(crate) fn dense() -> Project {
    let mut song = Project::default();
    for i in 0..48 {
        let mut t = Track::new(&format!("Channel {i}"), Sound::SYNTHS[i % 6]);
        t.volume_db = -28.;
        t.space = 0.18;
        t.delay = 0.12;
        for k in 0..32 {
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
    ui(&demo, Dock::Mixer, "Demo");
    ui(&song, Dock::Mixer, "48 tracks / 98,304 notes");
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
