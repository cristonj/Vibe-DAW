use super::*;
use crate::model::*;

fn section<T: Clone + Send + Sync + 'static>(
    ui: &mut Ui,
    name: &str,
    v: &mut Option<T>,
    default: T,
) {
    let id = ui.id().with(name);
    let mut on = v.is_some();
    if ui.add(switch(&mut on, name, MINT)).changed() {
        if let Some(old) = v.take() {
            ui.data_mut(|d| d.insert_temp(id, old));
        } else {
            *v = Some(ui.data(|d| d.get_temp(id)).unwrap_or(default));
        }
    }
}
fn parameters(ui: &mut Ui, fields: &mut [(&str, &mut f32, f32, f32)]) {
    parameter_grid(ui, |span| (span / 500.).min(10.), fields);
}
/// Effect chains to start from.
pub(crate) const PRESETS: [&str; 5] = ["Vocal", "Drum bus", "Bass", "Master glue", "Telephone"];
pub(crate) fn preset(name: &str) -> ChannelFx {
    let mut f = ChannelFx::default();
    let peak = |freq, gain_db| Band {
        kind: BandKind::Peak,
        freq,
        gain_db,
        q: 0.85,
    };
    match name {
        "Vocal" => {
            f.high_pass = Some(85.);
            f.eq = vec![peak(270., -2.), peak(3600., 2.5)];
            f.compressor = Some(Compressor::default());
        }
        "Drum bus" => {
            f.eq = vec![peak(80., 2.), peak(400., -2.)];
            f.compressor = Some(Compressor {
                attack_ms: 24.,
                release_ms: 90.,
                mix: 0.65,
                ..Default::default()
            });
        }
        "Bass" => {
            f.high_pass = Some(30.);
            f.eq = vec![peak(95., 2.), peak(750., 1.5)];
            f.width = 0.25;
        }
        "Master glue" => {
            f.compressor = Some(Compressor {
                ratio: 1.5,
                attack_ms: 30.,
                threshold_db: -12.,
                ..Default::default()
            });
            f.limiter_db = Some(-1.);
        }
        "Telephone" => {
            f.high_pass = Some(380.);
            f.eq = vec![
                peak(1500., 3.),
                Band {
                    kind: BandKind::LowPass,
                    ..peak(3200., 0.)
                },
            ];
            f.width = 0.;
        }
        _ => {}
    }
    f
}
impl Studio {
    pub(super) fn effects_window(&mut self, ctx: &Context) {
        if let Some(request) = self.inserts.panel.effects.take() {
            if let Some(channel) = request {
                if let Some(track) = self
                    .project
                    .tracks
                    .iter_mut()
                    .find(|t| t.channel_id() == channel)
                {
                    self.floating.effects.bind(track);
                    self.floating.effects.open = true;
                }
            } else {
                self.floating.master.open = true;
            }
        }
        if self.floating.master.open {
            self.draw_effects(ctx, None);
        }
        if self.floating.effects.open {
            if let Some(i) = self.floating.effects.track(&self.project) {
                self.draw_effects(ctx, Some(i));
            } else {
                self.floating.effects.open = false;
            }
        }
    }

    fn draw_effects(&mut self, ctx: &Context, index: Option<usize>) {
        let bar = self.project.meter.signature_at(self.cursor_beat()).length();
        let live = self.heard.last(index);
        let [gate, squeeze, limit] = self.meters.cut[usize::from(index.is_none())];
        let stale = index.is_none()
            && self
                .inserts
                .panel
                .levels
                .as_ref()
                .is_some_and(|l| l.song != self.project);
        let panel = &mut self.inserts.panel;
        let channel = index.map(|i| self.project.tracks[i].channel_id());
        let state = if index.is_none() {
            &mut self.floating.master
        } else {
            &mut self.floating.effects
        };
        let (fx, name, mut wet) = if let Some(i) = index {
            let t = &mut self.project.tracks[i];
            (
                &mut t.fx,
                t.name.as_str(),
                Some((&mut t.delay, &mut t.space)),
            )
        } else {
            (&mut self.project.master_fx, "MASTER", None)
        };
        let mut measure = false;
        let title = if index.is_none() {
            "Master effects".to_string()
        } else {
            format!("Effects · {name}")
        };
        let id = Id::new(("channel effects", index.is_none()));
        let content = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(10., 6.);
            ui.horizontal(|ui| {
                ui.ink_menu_button("Presets", |ui| {
                    for n in PRESETS.into_iter().chain(["Reset"]) {
                        if menu_item(ui, n, None) {
                            *fx = preset(n);
                        }
                    }
                });
                if ui.add(InkButton::new("Copy")).clicked() {
                    panel.clipboard = Some(fx.clone());
                }
                if ui
                    .add_enabled(panel.clipboard.is_some(), InkButton::new("Paste"))
                    .clicked()
                {
                    *fx = panel.clipboard.clone().unwrap();
                }
                ui.add_space(8.);
                let sides = panel.compare.entry(channel).or_default();
                sides.keys(ui, fx, &mut wet);
            });
            if index.is_none() {
                ui.horizontal_wrapped(|ui| {
                    measure = ui.add(InkButton::new("Measure loudness")).clicked();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        ui.label("Target");
                        for (value, name) in [(false, "−14"), (true, "−9")] {
                            if choice_key(ui, name, panel.target == value).clicked() {
                                panel.target = value;
                            }
                        }
                        label(ui, "LUFS");
                    });
                    if let Some(l) = &panel.levels {
                        ui.colored_label(if stale { DIM } else { MINT }, &l.text);
                        if stale {
                            label(ui, "before your last change");
                        } else if let Some(v) = l.lufs {
                            let target = if panel.target { -9. } else { -14. };
                            ui.label(format!("{} to target", units::signed_db(target - v)));
                        }
                    }
                });
            }
            if index.is_none()
                && let Some(live) = live
            {
                let now = live.loudness();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    for (name, value, about) in [
                        (
                            "Momentary",
                            now.momentary,
                            "Loudness of the last 0.4 seconds",
                        ),
                        ("Short", now.short, "Loudness of the last 3 seconds"),
                        (
                            "Integrated",
                            now.integrated,
                            "Loudness since playback started",
                        ),
                        (
                            "Peak",
                            now.true_peak,
                            "Highest true peak since playback started, dBTP",
                        ),
                    ] {
                        ui.colored_label(DIM, name).on_hover_text(about);
                        let text = value.map_or("–".into(), units::tenths);
                        let hot = name == "Peak" && value.is_some_and(|v| v > -0.1);
                        let ink = if hot { AMBER } else { MINT };
                        // A steady width keeps the row still while the numbers move.
                        ui.add_sized([38., 18.], Label::new(RichText::new(text).color(ink)));
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                let mut eq = (!fx.eq.is_empty()).then(|| fx.eq.clone());
                section(
                    ui,
                    "Equalizer",
                    &mut eq,
                    vec![Band {
                        kind: BandKind::Peak,
                        freq: 1000.,
                        gain_db: 0.,
                        q: 0.71,
                    }],
                );
                fx.eq = eq.unwrap_or_default();
                section(ui, "High pass", &mut fx.high_pass, 80.);
                if let Some(h) = &mut fx.high_pass {
                    ui.scope(|ui| {
                        ui.spacing_mut().interact_size = vec2(116., 34.);
                        let key = ui.add(number_key(
                            DragValue::new(h).range(20.0..=20000.).suffix(" Hz"),
                        ));
                        if !key.has_focus() {
                            step_arrows(ui, &key, h, 20., 20000.);
                        }
                    });
                }
            });
            graph::eq(ui, fx, live);
            ui.colored_label(
                DIM,
                "Double-click to add a band     Drag to shape     Scroll for Q     Right-click for type",
            );
            ui.separator();
            ui.horizontal(|ui| {
                section(ui, "Compressor", &mut fx.compressor, Compressor::default());
                if fx.compressor.is_some() {
                    meters::reduction(ui, squeeze);
                }
            });
            if let Some(c) = &mut fx.compressor {
                ui.horizontal(|ui| {
                    graph::transfer(ui, c);
                    ui.vertical(|ui| {
                        parameters(
                            ui,
                            &mut [
                                ("Threshold dB", &mut c.threshold_db, -80., 0.),
                                ("Ratio", &mut c.ratio, 1., 50.),
                                ("Attack ms", &mut c.attack_ms, 0.05, 500.),
                                ("Release ms", &mut c.release_ms, 1., 5000.),
                                ("Knee dB", &mut c.knee_db, 0., 24.),
                                ("Makeup dB", &mut c.makeup_db, -24., 24.),
                                ("Mix", &mut c.mix, 0., 1.),
                            ],
                        );
                    });
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                section(ui, "Gate", &mut fx.gate, Gate::default());
                if fx.gate.is_some() {
                    meters::reduction(ui, gate);
                }
            });
            if let Some(g) = &mut fx.gate {
                parameters(
                    ui,
                    &mut [
                        ("Threshold dB", &mut g.threshold_db, -80., 0.),
                        ("Attack ms", &mut g.attack_ms, 0.05, 500.),
                        ("Hold ms", &mut g.hold_ms, 0., 2000.),
                        ("Release ms", &mut g.release_ms, 1., 5000.),
                        ("Floor dB", &mut g.floor_db, -80., 0.),
                    ],
                );
            }
            ui.separator();
            section(ui, "Echo", &mut fx.echo, Echo::default());
            if let Some(e) = &mut fx.echo {
                ui.horizontal(|ui| {
                    chooser(
                        ui,
                        &crate::editor::Snap::length_label(e.beats.into()),
                        124.,
                        |ui| {
                            for (n, b) in [
                                ("1/16", 0.25),
                                ("1/8", 0.5),
                                ("1/4", 1.),
                                ("1/2", 2.),
                                ("1 bar", bar),
                            ] {
                                for (suffix, f) in
                                    [("", 1.), (" dotted", 1.5), (" triplet", 2. / 3.)]
                                {
                                    if b * f <= 8. {
                                        ui.selectable_value(
                                            &mut e.beats,
                                            b * f,
                                            format!("{n}{suffix}"),
                                        );
                                    }
                                }
                            }
                        },
                    );
                    tick(ui, &mut e.ping_pong, "Ping-pong");
                    if let Some((v, _)) = &mut wet {
                        ui.add(Slider::new(*v, 0.0..=1.).text("Wet"));
                    }
                });
                parameters(
                    ui,
                    &mut [
                        ("Feedback", &mut e.feedback, 0., 0.95),
                        ("Low cut Hz", &mut e.low_cut, 20., 20000.),
                        ("High cut Hz", &mut e.high_cut, 20., 20000.),
                    ],
                );
            }
            ui.separator();
            section(ui, "Reverb", &mut fx.reverb, Reverb::default());
            if let Some(r) = &mut fx.reverb {
                if let Some((_, v)) = &mut wet {
                    ui.add(Slider::new(*v, 0.0..=1.).text("Wet"));
                }
                parameters(
                    ui,
                    &mut [
                        ("Decay s", &mut r.decay, 0.1, 20.),
                        ("Predelay ms", &mut r.predelay_ms, 0., 250.),
                        ("Size", &mut r.size, 0., 1.),
                        ("Damping", &mut r.damping, 0., 1.),
                        ("Low cut Hz", &mut r.low_cut, 20., 20000.),
                    ],
                );
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.add(Slider::new(&mut fx.width, 0.0..=2.).text("Width"));
                tick(ui, &mut fx.invert_left, "Invert L");
                tick(ui, &mut fx.invert_right, "Invert R");
            });
            ui.horizontal(|ui| {
                section(ui, "Limiter", &mut fx.limiter_db, -1.);
                if fx.limiter_db.is_some() {
                    meters::reduction(ui, limit);
                }
            });
            if let Some(v) = &mut fx.limiter_db {
                ui.add(Slider::new(v, -24.0..=0.).text("Ceiling dB"));
            }
            if let Some(sides) = panel.compare.get_mut(&channel) {
                sides.keep(fx, &wet);
            }
        };
        floating_window(
            ctx,
            id,
            &title,
            state,
            vec2(554., 458.),
            index.is_none(),
            content,
        );
        if state.open && measure {
            self.measure();
        }
    }
}
#[test]
fn presets_validate() {
    for n in PRESETS {
        let fx = preset(n);
        assert!(!fx.is_default());
        fx.validate().unwrap();
    }
}
