//! Editor layout, pointer gestures and meter boundary tests.

use super::*;

#[test]
fn arrangement_header_fits_between_the_window_and_producer() {
    let ctx = Context::default();
    let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    for (width, scale) in [
        (360., 2.),
        (400., 1.5),
        (492., 1.25),
        (600., 1.),
        (692., 1.25),
    ] {
        for long in [false, true] {
            studio.project.loop_start = if long { 4000. } else { 0. };
            studio.project.loop_end = if long { MAX_BEATS } else { 32. };
            studio.zoom = if long { 10. } else { 1. };
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 340.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let out = ctx.run(input, |ctx| {
                CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| studio.arrangement(ui));
            });
            let mut ink = vec![];
            let mut plus = Rect::NOTHING;
            for item in &out.shapes {
                let rect = match &item.shape {
                    Shape::Text(t) => t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                    // Add track is drawn as two crossing strokes. Check their combined bounds.
                    Shape::LineSegment { points, stroke }
                        if points[0].y < 30.
                            && stroke.width == 2.2
                            && points[0].distance(points[1]) == 12. =>
                    {
                        plus = plus.union(item.shape.visual_bounding_rect());
                        continue;
                    }
                    // Only textured meshes are icons. Solid meshes are the keycaps behind them.
                    Shape::Mesh(m) if m.texture_id != TextureId::default() => m.calc_bounds(),
                    _ => continue,
                };
                if rect.is_positive() && rect.center().y < 30. {
                    ink.push(rect);
                }
            }
            assert!(plus.width() >= 12. && plus.height() >= 12.);
            ink.push(plus);
            ink.sort_unstable_by(|a, b| a.left().total_cmp(&b.left()));
            assert!(ink.len() >= 8, "Missing a control at {width}: {ink:?}");
            assert!(ink.iter().all(|r| r.left() >= 0. && r.right() <= width));
            assert!(
                ink.windows(2).all(|pair| pair[0].right() < pair[1].left()),
                "Overlapping Arrangement controls at {width}: {ink:?}"
            );
        }
    }
}

fn drag_note(start: f32, duration: f32, grip: f32, delta: Vec2) -> Note {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut c = Clip::new("Timing", 0., 64.);
    c.add(63, start, duration, 0.72);
    s.project.tracks[0].clips = vec![c].into();
    s.select(0, Some(0));
    s.note = Some(0);
    s.snap = 0.25;
    s.auditioning = true; // Do not open an output device while dragging.
    let mut tick = |events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 400.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| s.roll(ui, false));
            },
        )
    };
    for _ in 0..3 {
        let _ = tick(vec![]);
    }
    let out = tick(vec![]);
    let width = (duration * 28. - 2.).max(3.);
    let note = out
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            Shape::Rect(shape)
                if shape.fill == FG
                    && (shape.rect.width() - width).abs() < 0.01
                    && shape.rect.height() >= 13. =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("visible selected note");
    let origin = note.left_center() + vec2(grip * note.width(), 0.);
    let at = origin + delta;
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let _ = tick(vec![Event::PointerMoved(origin)]);
    let _ = tick(vec![button(origin, true)]);
    let _ = tick(vec![Event::PointerMoved(at)]);
    let _ = tick(vec![button(at, false)]);
    s.selected().unwrap().notes[0]
}

#[test]
fn pitch_drag_preserves_off_grid_onset_duration_and_velocity() {
    for delta in [0., 1.5, -1.5] {
        assert_eq!(
            drag_note(0.054, 2.6, 0.5, vec2(delta, -21.)),
            Note::new(64, 0.054, 2.6, 0.72)
        );
    }
}

#[test]
fn compact_sixteenth_has_distinct_grab_and_resize_areas() {
    assert_eq!(
        drag_note(1., 0.25, 0.5, vec2(7., 0.)),
        Note::new(63, 1.25, 0.25, 0.72)
    );
    assert_eq!(
        drag_note(1., 0.25, 0.9, vec2(7., 0.)),
        Note::new(63, 1., 0.5, 0.72)
    );
}

#[test]
fn cannot_add_a_track_past_the_meter_capacity() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
    s.project = crate::performance::dense();
    s.select(0, Some(0));
    s.add_track(Sound::Keys);
    assert_eq!(s.project.tracks.len(), MAX_TRACKS);
    assert_eq!(s.track, 0);
}

#[test]
fn meter_changes_reset_clip_and_step_grids_even_with_a_coarse_snap() {
    let mut p = Project::default();
    p.set_meter(1, Some(Signature::new(7, 8))).unwrap();
    p.set_meter(3, Some(Signature::new(3, 4))).unwrap();
    let m = &p.meter;
    assert_eq!(grid_cell(m, 0., 3.25, 1.), (3., 3.5));
    assert_eq!(grid_cell(m, 0., 3.5, 1.), (3.5, 4.5));
    assert_eq!(snap_at(m, 0., 3.4, 1.), 3.5);
    assert_eq!(snap_at(m, 0., 3.6, 1.), 3.5);
    assert_eq!(snap_at(m, 0., 6.8, 1.), 7.);
    assert_eq!(grid_cell(m, 1.25, 2., 1.), (1.25, 2.25));
    assert_eq!(pattern(m, 6.75), Clip::new("Pattern", 3.5, 3.5));
    assert_eq!(pattern(m, 7.), Clip::new("Pattern", 7., 3.));
    assert_eq!(pattern(m, MAX_BEATS).end(), MAX_BEATS);
}
