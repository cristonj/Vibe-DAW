use super::*;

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
