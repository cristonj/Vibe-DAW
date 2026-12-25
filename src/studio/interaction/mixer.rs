//! Channel strips: the pinned master, dragging a strip and the clip light.

use super::*;

fn mixer(width: f32, tracks: usize) -> Harness {
    let mut h = Harness::new(width, 1.);
    let first = h.studio.project.tracks[0].clone();
    h.studio.project.tracks = (0..tracks)
        .map(|i| {
            let mut t = first.duplicate_channel();
            t.clips.clear();
            t.name = format!("Strip {i}");
            t
        })
        .collect::<Vec<_>>();
    h.studio.select(0, None);
    h.studio.dock = Dock::Mixer;
    for _ in 0..3 {
        h.tick(vec![]);
    }
    h
}
/// Where a strip's name is, not the track header's.
fn strip(out: &FullOutput, name: &str) -> Rect {
    let named = |s: &egui::epaint::ClippedShape| match &s.shape {
        Shape::Text(t) if t.galley.text() == name && t.pos.y > 360. => {
            Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
        }
        _ => None,
    };
    let found = out.shapes.iter().filter_map(named).next_back();
    found.unwrap_or_else(|| panic!("no strip named {name}"))
}

#[test]
fn the_master_stays_in_view_with_many_tracks() {
    // Windows scales in between put the edge of the tracks inside a pixel.
    let scales = [1., 1.25, 1.5, 1.75];
    let widths = [800., 811., 1100., 1440.];
    for (width, scale) in widths.into_iter().flat_map(|w| scales.map(|s| (w, s))) {
        let mut h = mixer(width, 12);
        h.scale = scale;
        h.studio.show_producer = false;
        h.tick(vec![]);
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let master = strip(&out, "Master");
        assert!(
            master.right() < width && master.left() > width - 170.,
            "{width}"
        );
        // The first strip starts at the left of the scrolled part.
        assert!(strip(&out, "Strip 0").right() < master.left());
        // The fade covers all that the scrolled part draws, up to its last pixel.
        let clip = out.shapes.iter().rev().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Strip 0" && t.pos.y > 360. => Some(s.clip_rect),
            _ => None,
        });
        let clip = clip.expect("a strip");
        let covered = out.shapes.iter().any(|s| match &s.shape {
            Shape::Mesh(m) => {
                let r = m.calc_bounds();
                let end = m.vertices.iter().filter(|v| v.pos.x == r.right());
                // Clipping rounds to whole pixels, and a pixel is filled when
                // the fade reaches past its middle.
                let last = (clip.right() * scale).round() - 0.5;
                r.right() * scale > last
                    && r.left() > clip.right() - 60.
                    && r.top() < master.top()
                    && r.bottom() >= clip.bottom() - 2.
                    && end.clone().count() > 1
                    && end.clone().all(|v| v.color.a() == 255)
            }
            _ => false,
        });
        // All twelve fit in the widest window.
        assert_eq!(covered, width < 1440., "{width} at {scale}: {clip:?}");
    }
}

#[test]
fn dragging_a_strip_by_its_name_reorders_once_and_undoes_once() {
    let mut h = mixer(1440., 4);
    h.studio.show_producer = false;
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let from = strip(&out, "Strip 2").center();
    let to = strip(&out, "Strip 0").center() - vec2(40., 0.);
    let names = |h: &Harness| {
        let tracks = h.studio.project.tracks.iter();
        tracks.map(|t| t.name.clone()).collect::<Vec<_>>()
    };
    let ids: Vec<_> = h.studio.project.tracks.iter().map(|t| t.id.0).collect();
    h.drag(from, to);
    assert_eq!(names(&h), ["Strip 2", "Strip 0", "Strip 1", "Strip 3"]);
    assert_eq!(h.studio.project.tracks[0].id.0, ids[2]);
    // A click still only selects.
    let out = h.tick(vec![]);
    h.click_at(strip(&out, "Strip 3").center());
    assert_eq!(h.studio.track, 3);
    h.undo();
    assert_eq!(names(&h), ["Strip 0", "Strip 1", "Strip 2", "Strip 3"]);
}

#[test]
fn the_clip_light_stays_on_until_it_is_clicked() {
    let mut h = mixer(1440., 3);
    h.studio.show_producer = false;
    let mut l = crate::audio::Levels::default();
    l.tracks[1] = [1.2, 0.3];
    let ids: Vec<_> = h.studio.project.tracks.iter().map(|t| t.id.0).collect();
    h.studio.meters.hear(ids.iter().copied(), &l, 0.02);
    for _ in 0..200 {
        h.tick(vec![]);
    }
    let out = h.tick(vec![]);
    let number = strip(&out, "+1.6").center();
    h.click_at(number);
    assert!(!h.studio.meters.track(ids[1]).over());
}

#[test]
fn the_master_lane_is_drawn_like_any_other() {
    let mut h = mixer(1440., 3);
    h.studio.show_producer = false;
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let fader = strip(&out, "Master").center() + vec2(-6., 80.);
    h.pointer_click(fader, PointerButton::Secondary);
    h.click("Edit automation");
    assert!(h.studio.lane.master && h.studio.dock == Dock::Automation);
    for _ in 0..3 {
        h.tick(vec![]);
    }
    let out = h.tick(vec![]);
    let place = strip(&out, "−24.0 dB").right_center() + vec2(300., 0.);
    h.click_at(place);
    let lane = h.studio.project.master_automation.lanes().next().unwrap();
    assert_eq!(lane.points.len(), 2, "an anchor and the new point");
    let tracks = &h.studio.project.tracks;
    assert!(tracks.iter().all(|t| t.automation.is_empty()));
    h.studio.delete_automation_point();
    let left = h.studio.project.master_automation.lanes().next();
    assert_eq!(left.unwrap().points.len(), 1);
    // The menu leads back to a track.
    h.click("Master");
    h.click("2 Strip 1");
    assert!(!h.studio.lane.master && h.studio.track == 1);
}

#[test]
fn the_pencil_draws_in_one_undo_step_and_other_lanes_open_by_name() {
    let mut h = mixer(1440., 2);
    h.studio.show_producer = false;
    let pan = h.studio.project.tracks[0]
        .automation
        .lane_mut(AutomationTarget::Pan);
    pan.points = vec![AutomationPoint::new(0., 0.5)].into();
    h.studio.open_automation(0, AutomationTarget::Volume);
    for _ in 0..3 {
        h.tick(vec![]);
    }
    let before = h.studio.project.clone();
    h.key(Key::B);
    assert!(h.studio.lane.pencil && h.studio.pen == Default::default());
    let out = h.tick(vec![]);
    let from = strip(&out, "−24.0 dB").right_center() + vec2(100., 0.);
    h.drag(from, from + vec2(240., -30.));
    let volume = |h: &Harness| {
        let lanes = &h.studio.project.tracks[0].automation;
        lanes.lane(AutomationTarget::Volume).map(|l| l.points.len())
    };
    let count = volume(&h).unwrap();
    assert!((3..10).contains(&count), "{count} points");
    h.tick(vec![]);
    h.undo();
    let left = &h.studio.project;
    assert_eq!(left.tracks[0].automation, before.tracks[0].automation);
    assert!(*left == before);
    // The faint pan curve ends in its name at the right of the graph.
    let out = h.tick(vec![]);
    let names = Harness::spots(&out, "Pan");
    let name = names.iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    h.click_at(*name);
    assert_eq!(h.studio.lane.target(), AutomationTarget::Pan);
    assert!(h.studio.project == before);
}
/// An effect as a song has it, on a computer without the plug-in.
fn effect(name: &str, instrument: bool) -> crate::plugins::Slot {
    crate::plugins::Entry {
        path: "C:/none.vst3".into(),
        uid: "a".repeat(32),
        name: name.into(),
        instrument,
        controls: vec![],
        programs: None,
    }
    .slot()
}

#[test]
fn dragging_an_effect_in_the_rack_matches_the_menu_and_undoes_once() {
    let mut h = mixer(1440., 2);
    let rack = [
        ("Keys", true),
        ("Echo", false),
        ("Drive", false),
        ("Reverb", false),
    ];
    h.studio.project.tracks[0].sound = Sound::Keys;
    h.studio.project.tracks[0].inserts = rack.map(|(n, i)| effect(n, i)).to_vec().into();
    let track = h.studio.project.tracks[0].clone();
    h.studio.inserts.open(&track);
    h.tick(vec![]);
    let names = |h: &Harness| {
        let slots = h.studio.project.tracks[0].inserts.iter();
        slots.map(|s| s.name.clone()).collect::<Vec<_>>()
    };
    let row = |h: &mut Harness, name: &str| {
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let ink = Harness::ink(&h.tick(vec![]), name);
        // The handle is left of the switch.
        let left = Harness::ink(&h.tick(vec![]), "1   Keys").left();
        pos2(left - 54., ink.center().y)
    };
    let from = row(&mut h, "4   Reverb");
    let to = row(&mut h, "2   Echo") - vec2(0., 12.);
    h.drag(from, to);
    assert_eq!(names(&h), ["Keys", "Reverb", "Echo", "Drive"]);
    h.tick(vec![]);
    h.undo();
    assert_eq!(names(&h), ["Keys", "Echo", "Drive", "Reverb"]);
    // Above the instrument is still after it.
    let from = row(&mut h, "3   Drive");
    let to = row(&mut h, "1   Keys") - vec2(0., 20.);
    h.drag(from, to);
    assert_eq!(names(&h), ["Keys", "Drive", "Echo", "Reverb"]);
}

#[test]
fn the_master_volume_is_in_view_at_every_width_and_the_loop_resets_in_one_click() {
    for width in [800., 1000., 1440., 1900.] {
        let mut h = Harness::new(width, 1.);
        h.studio.show_producer = false;
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let above = h.studio.volume_above;
        assert_eq!(above, width > 1200., "{width} {:?}", h.ctx.screen_rect());
        // The slider's place: beside Saved above, beside the level below.
        let out = h.tick(vec![]);
        let rail = if above {
            let next = Harness::ink(&out, "Save").left() - 26.;
            pos2(next - 116., 24.)
        } else {
            let level = Harness::ink(&out, "−∞ dBFS");
            pos2(level.left() - 166., level.center().y)
        };
        let before = h.studio.project.master_db;
        h.drag(rail, rail - vec2(18., 0.));
        assert!(h.studio.project.master_db < before - 6., "{width}");
        for _ in 0..3 {
            h.tick(vec![]);
        }
        h.undo();
        assert_eq!(h.studio.project.master_db, before);
        // The speaker is left of the slider and leaves the song alone.
        let song = h.studio.project.clone();
        for muted in [true, false] {
            h.click_at(rail - vec2(66., 0.));
            assert_eq!(h.studio.speakers.muted, muted, "{width}");
        }
        assert!(h.studio.project == song);
        // The number right of it opens presets and favorites.
        h.click_at(rail + vec2(84., 0.));
        h.tick(vec![]);
        h.click("−6 dB");
        assert_eq!(h.studio.project.master_db, -6., "{width}");
        let number = Harness::ink(&h.tick(vec![]), "Master volume");
        let star = pos2(number.left() + 287., number.center().y);
        h.click_at(star);
        assert_eq!(h.studio.producer.studio_prefs().volumes, [-6.], "{width}");
        h.click("0 dB");
        assert_eq!(h.studio.project.master_db, 0.);
        h.click_at(star);
        assert_eq!(h.studio.producer.studio_prefs().volumes, [0., -6.]);
        h.click_at(star);
        assert_eq!(h.studio.producer.studio_prefs().volumes, [-6.]);
    }
    let mut h = Harness::new(1440., 1.);
    h.studio.show_producer = false;
    let whole = h.studio.project.whole();
    h.studio.loop_whole_song();
    let shown = |out: &FullOutput| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Whole song"))
    };
    h.tick(vec![]);
    assert!(!shown(&h.tick(vec![])), "nothing to reset");
    h.studio.project.loop_end = 8.;
    h.studio.selected_range = Some((4., 8.));
    for _ in 0..3 {
        h.tick(vec![]);
    }
    h.click("Whole song");
    let p = &h.studio.project;
    assert_eq!((p.loop_start, p.loop_end), whole);
    assert!(h.studio.selected_range.is_none() && !shown(&h.tick(vec![])));
}

#[test]
fn the_highest_level_stays_clear_of_the_keys_above_it() {
    for (height, tall) in [(680., false), (1100., true)] {
        let mut h = mixer(1440., 3);
        h.size.y = height;
        h.tick(vec![]);
        if tall {
            let key = Id::new(("dock", h.studio.workspace.id, h.studio.panes.collapsed));
            let dock = containers::panel::PanelState::load(&h.ctx, key).unwrap();
            let edge = dock.rect.center_top();
            h.drag(edge, edge - vec2(0., 200.));
        }
        let mut levels = crate::audio::Levels::default();
        levels.tracks[..3].fill([0.5; 2]);
        (levels.mix, levels.over) = ([0.5; 2], 0.5);
        let ids: Vec<_> = h.studio.project.tracks.iter().map(|t| t.id.0).collect();
        h.studio.meters.hear(ids.into_iter(), &levels, 0.02);
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let all = |text: &str| Harness::spots(&out, text);
        let numbers = all("−6.0");
        assert_eq!(numbers.len(), 4, "{height}");
        // The face behind a number over 0 dB is 13 points high.
        let top = numbers.iter().map(|at| at.y).fold(f32::MAX, f32::min) - 6.5;
        let keys = all("Effects");
        let keys = keys.iter().filter(|at| at.x > 330.).map(|at| at.y + 12.);
        assert_eq!(keys.clone().count() > 1, tall, "{height}");
        let above = keys.fold(all("STEREO")[0].y + 5., f32::max);
        assert!(top - above > 3., "{height}: {above} to {top}");
    }
}
