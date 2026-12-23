//! Interaction and geometry checks for console controls.

use super::*;

fn gesture(
    ctx: &Context,
    pos: Pos2,
    pressed: Option<bool>,
    shift: bool,
    mut show: impl FnMut(&mut Ui),
) {
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    let mut events = vec![Event::PointerMoved(pos)];
    if let Some(pressed) = pressed {
        events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 300.))),
            events,
            modifiers,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, &mut show);
        },
    );
}

#[test]
fn arrows_step_without_entering_text_and_stop_at_limits() {
    let ctx = Context::default();
    let mut value = 0.99;
    let mut frame = |pos, pressed| {
        let mut rect = Rect::NOTHING;
        gesture(&ctx, pos, pressed, false, |ui| {
            ui.spacing_mut().interact_size = vec2(110., 34.);
            let key = ui.add(number_key(DragValue::new(&mut value).range(0.0..=1.)));
            rect = key.rect;
            assert!(!key.has_focus());
            step_arrows(ui, &key, &mut value, 0., 1.);
        });
        (rect, value)
    };
    let right = frame(Pos2::ZERO, None).0.right_center();
    for (offset, expected) in [(-8., 1.), (-8., 1.), (8., 0.99)] {
        let pos = right + vec2(-10., offset);
        frame(pos, Some(true));
        assert_eq!(frame(pos, Some(false)).1, expected);
    }
}

#[test]
fn cap_keeps_grip_through_drag_threshold_and_shift() {
    for (fine, expected) in [(false, 0.60), (true, 0.515)] {
        let ctx = Context::default();
        let mut value = 0.5;
        let mut frame = |y, pressed| {
            gesture(&ctx, pos2(70., y), pressed, fine, |ui| {
                let hit = ui.interact(
                    Rect::from_min_size(pos2(50., 30.), vec2(40., 220.)),
                    ui.id().with("fader"),
                    Sense::click_and_drag(),
                );
                value = travel(&hit, value, 40., 200., true, 0.4);
            });
            value
        };
        frame(146., None);
        assert_eq!(frame(146., Some(true)), 0.5);
        assert_eq!(frame(147., None), 0.5);
        frame(156., None);
        frame(166., None);
        let last = frame(166., Some(false));
        assert!((last - expected).abs() < 1e-5, "{last}");
    }
}

#[test]
fn slider_clicks_stay_on_cap_jump_in_slot_and_double_click_resets() {
    let ctx = Context::default();
    let mut value = 0.5;
    let mut frame = |x, pressed| {
        gesture(&ctx, pos2(x, 70.), pressed, false, |ui| {
            let hit = ui.interact(
                Rect::from_min_size(pos2(30., 50.), vec2(220., 40.)),
                ui.id().with("pan"),
                Sense::click_and_drag(),
            );
            value = travel(&hit, value, 40., 200., false, 0.5);
        });
        value
    };
    frame(144., None);
    frame(144., Some(true));
    assert_eq!(frame(144., Some(false)), 0.5);
    for _ in 0..45 {
        frame(200., None);
    }
    frame(200., Some(true));
    assert_eq!(frame(200., Some(false)), 0.8);
    frame(200., Some(true));
    assert_eq!(frame(200., Some(false)), 0.5);
}

#[test]
fn switch_accepts_label_click_and_thumb_drag_and_respects_disabled_state() {
    let ctx = Context::default();
    let mut on = false;
    let mut frame = |x, pressed, enabled| {
        gesture(&ctx, pos2(x, 20.), pressed, false, |ui| {
            ui.add_enabled(enabled, switch(&mut on, "Attach mix", MINT));
        });
        on
    };
    frame(70., None, true);
    assert!(!frame(70., Some(true), true));
    assert!(frame(70., Some(false), true));
    frame(31., Some(true), true);
    assert!(!frame(14., None, true));
    frame(14., Some(false), true);
    frame(70., None, false);
    frame(70., Some(true), false);
    assert!(!frame(70., Some(false), false));
}

#[test]
fn switches_use_one_color_mark_only_on_and_reserve_no_empty_label() {
    for (accent, expected) in [(ACCENT, MINT), (VIOLET, MINT), (AMBER, AMBER)] {
        for on in [false, true] {
            let ctx = Context::default();
            crate::skin::theme(&ctx);
            ctx.style_mut(|s| s.animation_time = 0.);
            let mut width = 0.;
            let out = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    width = ui.add(switch(&mut on.clone(), "", accent)).rect.width();
                });
            });
            assert_eq!(width, 31.);
            let marks = out
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::LineSegment { .. }))
                .count();
            assert_eq!(marks, usize::from(on));
            let filled = out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == expected));
            assert_eq!(filled, on);
        }
    }
}
