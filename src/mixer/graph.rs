use super::*;
use crate::model::*;
use std::f64::consts::TAU;

// Evaluate the strip biquads at export rate, in double precision near DC.
fn response(b: Band, hz: f32) -> f32 {
    use BandKind::*;
    let (s, c) = (TAU * (b.freq as f64 / 48000.).min(0.49)).sin_cos();
    let a = s / (2. * b.q as f64);
    let g = 10f64.powf(b.gain_db as f64 / 40.);
    let r = 2. * g.sqrt() * a;
    let (u, v) = (g + 1., g - 1.);
    let [b0, b1, b2, a0, a1, a2] = match b.kind {
        Peak => [
            1. + a * g,
            -2. * c,
            1. - a * g,
            1. + a / g,
            -2. * c,
            1. - a / g,
        ],
        Notch => [1., -2. * c, 1., 1. + a, -2. * c, 1. - a],
        LowPass => [
            (1. - c) * 0.5,
            1. - c,
            (1. - c) * 0.5,
            1. + a,
            -2. * c,
            1. - a,
        ],
        HighPass => [
            (1. + c) * 0.5,
            -1. - c,
            (1. + c) * 0.5,
            1. + a,
            -2. * c,
            1. - a,
        ],
        LowShelf => [
            g * (u - v * c + r),
            2. * g * (v - u * c),
            g * (u - v * c - r),
            u + v * c + r,
            -2. * (v + u * c),
            u + v * c - r,
        ],
        HighShelf => [
            g * (u + v * c + r),
            -2. * g * (v + u * c),
            g * (u + v * c - r),
            u - v * c + r,
            2. * (v - u * c),
            u - v * c - r,
        ],
    };

    let (s, c) = (TAU * hz as f64 / 48000.).sin_cos();
    let power = |x: f64, y: f64, z: f64| ((x + z) * c + y).powi(2) + ((x - z) * s).powi(2);
    (10. * (power(b0, b1, b2) / power(a0, a1, a2)).max(1e-12).log10()) as f32
}
pub(super) fn eq(ui: &mut Ui, fx: &mut ChannelFx, live: Option<&crate::dsp::live::Live>) {
    let (r, hit) =
        ui.allocate_exact_size(vec2(ui.available_width(), 162.), Sense::click_and_drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 5., BASE);
    let x = |hz: f32| r.left() + r.width() * (hz / 20.).log10() / 3.;
    let y = |db: f32| r.center().y - db * r.height() / 48.;
    let freq = |v: f32| 20. * 1000f32.powf(v);
    if let Some(live) = live {
        let curve = live.curve();
        let mut fill = Mesh::default();
        let mut top = Vec::with_capacity(curve.len());
        for (i, db) in curve.iter().enumerate() {
            let at = pos2(
                r.left() + r.width() * i as f32 / (curve.len() - 1) as f32,
                r.bottom() - r.height() * ((*db + 90.) / 90.).clamp(0., 1.),
            );
            let k = fill.vertices.len() as u32;
            fill.colored_vertex(at, MINT.gamma_multiply(0.30));
            fill.colored_vertex(pos2(at.x, r.bottom()), MINT.gamma_multiply(0.06));
            if k > 0 {
                fill.add_triangle(k - 2, k - 1, k);
                fill.add_triangle(k, k - 1, k + 1);
            }
            top.push(at);
        }
        p.add(fill);
        p.add(Shape::line(
            top,
            Stroke::new(1_f32, MINT.gamma_multiply(0.55)),
        ));
    } else {
        text(
            &p,
            r.center_top() + vec2(0., 10.),
            Align2::CENTER_TOP,
            "Press Play to see the spectrum",
            12.,
            DIM,
        );
    }
    for (hz, name) in [
        (50., "50"),
        (100., "100"),
        (500., "500"),
        (1000., "1k"),
        (5000., "5k"),
        (10000., "10k"),
    ] {
        line(&p, pos2(x(hz), r.top()), pos2(x(hz), r.bottom()), RAISED);
        text(
            &p,
            pos2(x(hz) + 3., r.bottom() - 4.),
            Align2::LEFT_BOTTOM,
            name,
            10.,
            DIM,
        );
    }
    for db in [-12., 0., 12.] {
        line(&p, pos2(r.left(), y(db)), pos2(r.right(), y(db)), RAISED);
        text(
            &p,
            pos2(r.left() + 4., y(db) - 2.),
            Align2::LEFT_BOTTOM,
            if db == 0. {
                "0".into()
            } else {
                format!("{db:+}")
            },
            10.,
            DIM,
        );
    }
    let hp = fx.high_pass.map(|freq| Band {
        kind: BandKind::HighPass,
        freq,
        q: 0.707,
        gain_db: 0.,
    });
    let curve = (0..=400)
        .map(|n| {
            let f = freq(n as f32 / 400.);
            pos2(
                x(f),
                y(fx.eq
                    .iter()
                    .copied()
                    .chain(hp)
                    .map(|b| response(b, f))
                    .sum()),
            )
        })
        .collect();
    p.add(Shape::line(curve, Stroke::new(2_f32, MINT)));
    // A filter without gain keeps its number on the 0 dB line.
    let node = |b: &Band| {
        pos2(
            x(b.freq),
            y(if b.kind.uses_gain() { b.gain_db } else { 0. }),
        )
    };
    let near = |pos: Pos2| fx.eq.iter().rposition(|b| node(b).distance(pos) < 12.);
    let key = hit.id.with("band");
    if let Some(pos) = hit.interact_pointer_pos() {
        let selected = near(pos);
        if hit.drag_started() || hit.secondary_clicked() || hit.clicked() {
            let pick = near(ui.input(|i| i.pointer.press_origin()).unwrap_or(pos));
            ui.data_mut(|d| d.insert_temp(key, pick));
        }
        let f = freq(((pos.x - r.left()) / r.width()).clamp(0., 1.));
        let gain = ((r.center().y - pos.y) * 48. / r.height()).clamp(-24., 24.);
        if hit.double_clicked() && selected.is_none() && fx.eq.len() < MAX_BANDS {
            fx.eq.push(Band {
                freq: f,
                gain_db: gain,
                q: 0.71,
                kind: BandKind::Peak,
            });
        }
        if hit.dragged()
            && let Some(i) = ui.data(|d| d.get_temp::<Option<usize>>(key)).flatten()
            && let Some(b) = fx.eq.get_mut(i)
        {
            b.freq = f;
            if b.kind.uses_gain() {
                b.gain_db = gain;
            } else {
                b.q = (b.q * (-hit.drag_delta().y * 0.02).exp()).clamp(0.1, 18.);
            }
        }
    }
    if let Some(pos) = hit.hover_pos()
        && let Some(i) = fx.eq.iter().rposition(|b| node(b).distance(pos) < 12.)
    {
        let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
        let b = &mut fx.eq[i];
        b.q = (b.q * (delta * 0.008).exp()).clamp(0.1, 18.);
        let gain = if b.kind.uses_gain() {
            format!("    {}", units::signed_db(b.gain_db))
        } else {
            String::new()
        };
        let name = b.kind.display_name();
        hit.clone()
            .on_hover_text(format!("{name}    {:.0} Hz{gain}    Q {:.2}", b.freq, b.q));
    }
    for (i, b) in fx.eq.iter().enumerate() {
        p.circle_filled(node(b), 8., MINT);
        text(
            &p,
            node(b),
            Align2::CENTER_CENTER,
            (i + 1).to_string(),
            11.,
            BASE,
        );
    }
    hit.context_menu(|ui| {
        if let Some(i) = ui.data(|d| d.get_temp::<Option<usize>>(key)).flatten()
            && let Some(b) = fx.eq.get_mut(i)
        {
            for kind in [
                BandKind::Peak,
                BandKind::LowShelf,
                BandKind::HighShelf,
                BandKind::HighPass,
                BandKind::LowPass,
                BandKind::Notch,
            ] {
                if ui
                    .ink_selectable_value(&mut b.kind, kind, kind.display_name())
                    .clicked()
                {
                    ui.close();
                }
            }
            if menu_item(ui, "Reset band", None) {
                b.gain_db = 0.;
                b.q = 0.71;
                b.kind = BandKind::Peak;
            }
            if menu_item(ui, "Remove band", None) {
                fx.eq.remove(i);
            }
        } else if menu_item(ui, "Reset EQ", None) {
            fx.eq.clear();
        }
    });
}
pub(super) fn transfer(ui: &mut Ui, g: &Compressor) {
    let (r, _) = ui.allocate_exact_size(vec2(116., 96.), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4., BASE);
    line(&p, r.left_bottom(), r.right_top(), RAISED);
    let points = (0..=160)
        .map(|n| {
            let input = n as f32 / 2. - 80.;
            let over = input - g.threshold_db;
            let k = g.knee_db;
            let reduction = if over.abs() < k * 0.5 {
                (over + k * 0.5).powi(2) / (2. * k)
            } else {
                over.max(0.)
            } * (1. - 1. / g.ratio);
            let out = input
                + 20. * (1. + g.mix * (10f32.powf((g.makeup_db - reduction) / 20.) - 1.)).log10();
            pos2(
                r.right() + r.width() * input / 80.,
                r.top() - r.height() * out / 80.,
            )
        })
        .collect();
    p.add(Shape::line(points, Stroke::new(2_f32, MINT)));
}
#[test]
fn peak_response_matches_gain() {
    let b = Band {
        kind: BandKind::Peak,
        freq: 80.,
        gain_db: 9.,
        q: 3.,
    };
    assert!((response(b, 80.) - 9.).abs() < 0.001);
}
#[test]
fn dragging_a_notch_changes_its_width_and_keeps_its_gain() {
    let ctx = Context::default();
    let mut fx = ChannelFx {
        eq: vec![Band {
            kind: BandKind::Notch,
            freq: 632.45,
            gain_db: 9.,
            q: 1.,
        }],
        ..Default::default()
    };
    // 632 Hz is the middle of the graph, and 0 dB is its middle row.
    let from = pos2(200., 81.);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for events in [
        vec![Event::PointerMoved(from)],
        vec![press(from, true)],
        vec![Event::PointerMoved(from - vec2(0., 30.))],
        vec![Event::PointerMoved(from - vec2(0., 40.))],
        vec![press(from - vec2(0., 40.), false)],
    ] {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| eq(ui, &mut fx, None));
        });
    }
    assert_eq!(fx.eq[0].gain_db, 9.);
    assert!(fx.eq[0].q > 1.5, "{}", fx.eq[0].q);
}
