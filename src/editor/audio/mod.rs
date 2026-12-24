use super::*;
use crate::{
    dsp::{analysis, tune::Tuning},
    edit,
};
use std::sync::{Arc, OnceLock};
pub(crate) mod jobs;
mod wave;
pub(crate) mod work;
use jobs::Tool;

#[derive(Clone, Default)]
struct Detection {
    bpm: Option<f32>,
    beats: Vec<f32>,
    hits: Vec<f32>,
}
#[derive(Clone)]
struct Controls {
    group: usize,
    zoom: f32,
    offset: f32,
    bars: u32,
    bpm: Option<f32>,
    grid: f32,
    strength: f32,
    tune: Tuning,
    analysis: Arc<OnceLock<Detection>>,
}
impl Controls {
    fn new(sample: Arc<crate::files::Sample>, ctx: Context) -> Self {
        let analysis = Arc::new(OnceLock::new());
        let result = analysis.clone();
        std::thread::spawn(move || {
            let f = &sample.frames;
            let rate = sample.rate;
            let hits = analysis::transients(f, rate, 0.55)
                .into_iter()
                .map(|h| h.second)
                .collect();
            let t = analysis::tempo(f, rate, None);
            let _ = result.set(Detection {
                hits,
                bpm: t.as_ref().map(|t| t.bpm),
                beats: t.map(|t| t.beats).unwrap_or_default(),
            });
            ctx.request_repaint();
        });
        Self {
            group: 0,
            zoom: 1.,
            offset: 0.,
            bars: 4,
            bpm: None,
            grid: 0.25,
            strength: 1.,
            tune: Tuning::default(),
            analysis,
        }
    }
}
fn tools_menu(ui: &mut Ui, s: &Studio, ids: &[edit::ClipId], v: &mut Controls) {
    let run = |ui: &mut Ui, name: &str, tool| {
        if menu::clicked(ui, name) {
            jobs::run(s, ids.to_vec(), tool)
        }
    };
    context::submenu(ui, "Repair", |ui| {
        for (name, tool) in [
            ("Reduce noise", Tool::Noise),
            ("Remove clicks", Tool::Clicks),
            ("Repair clipping", Tool::Clip),
            ("Remove hum", Tool::Hum),
            ("De-ess", Tool::Ess),
            ("Quiet breaths", Tool::Breath),
        ] {
            run(ui, name, tool)
        }
    });
    context::submenu(ui, "Tune vocal", |ui| {
        let t = &mut v.tune;
        ui.horizontal(|ui| {
            if ui.ink_small_button("Natural").clicked() {
                t.strength = 0.68;
                t.glide_ms = 70.;
                t.vibrato = 1.;
            }
            if ui.ink_small_button("Hard").clicked() {
                t.strength = 1.;
                t.glide_ms = 0.;
                t.vibrato = 0.;
            }
        });
        inspector(ui, "Strength", &mut t.strength, 0.0..=1., 0.01);
        inspector(ui, "Glide (ms)", &mut t.glide_ms, 0.0..=500., 1.);
        ui.horizontal(|ui| {
            if ui.ink_small_button("Chromatic").clicked() {
                t.classes = [true; 12]
            }
            if let Some(scale) = crate::editor::tools::scale(&s.project.key)
                && ui.ink_small_button(&s.project.key).clicked()
            {
                t.classes = scale
            }
        });
        for row in 0..2 {
            ui.horizontal(|ui| {
                for i in row * 6..row * 6 + 6 {
                    if ui
                        .ink_selectable(
                            t.classes[i],
                            [
                                "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                            ][i],
                        )
                        .clicked()
                    {
                        t.classes[i] = !t.classes[i]
                    }
                }
            });
        }
        if t.classes.contains(&true) {
            run(ui, "Tune to selected notes", Tool::Tune(t.clone()))
        }
    });
    context::submenu(ui, "Align to recording", |ui| {
        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
            for (i, t) in s.project.tracks.iter().enumerate() {
                for (j, c) in t.clips.iter().enumerate() {
                    if c.sample.is_some() && !ids.contains(&(i, j)) {
                        run(ui, &format!("{} · {}", t.name, c.name), Tool::Align(c.id.0))
                    }
                }
            }
        });
    });
    if menu::clicked(ui, "Write lyrics from vocal") {
        jobs::lyrics(s, ids.to_vec());
    }
    run(ui, "Split into stems (estimate)", Tool::Stems);
    run(ui, "Detect key and tempo", Tool::Detect);
    context::submenu(ui, "Normalize", |ui| {
        run(ui, "Peak · -1 dB", Tool::Peak);
        run(ui, "Loudness · -14 LUFS", Tool::Lufs);
    });
    context::submenu(ui, "Quantize attacks", |ui| {
        ui.horizontal(|ui| {
            for (name, value) in [("1/4", 1.), ("1/8", 0.5), ("1/16", 0.25), ("1/32", 0.125)] {
                if ui.ink_selectable(value == v.grid, name).clicked() {
                    v.grid = value
                }
            }
        });
        inspector(ui, "Strength", &mut v.strength, 0.0..=1., 0.01);
        run(ui, "Quantize", Tool::Quantize(v.grid, v.strength));
    });
    run(ui, "Strip silence", Tool::Strip);
}

impl Studio {
    pub(super) fn audio_controls(&mut self, ui: &mut Ui) {
        self.take_lane(ui);
        let Some(c) = self.selected().cloned() else {
            return;
        };
        let Some(sample) = c.sample.and_then(|i| self.project.samples.get(i)).cloned() else {
            return;
        };
        let id = (self.track, self.clip.unwrap());
        let ids: Vec<_> = self.clip_ids(id.0, id.1).into_iter().collect();
        let key = Id::new(("wave", c.id.0, Arc::as_ptr(&sample) as usize));
        let mut v = ui
            .ctx()
            .data(|d| d.get_temp::<Controls>(key))
            .unwrap_or_else(|| Controls::new(sample.clone(), ui.ctx().clone()));
        let mut draft = c.clone();
        let old_zoom = v.zoom;
        ui.horizontal_wrapped(|ui| {
            self.listen_buttons(ui);
            zoom::clip_zoom(ui, &mut v.zoom, 1.);
            ui.separator();
            let tools = ui.add(InkButton::new("Audio tools").dropdown());
            Popup::menu(&tools).show(|ui| tools_menu(ui, self, &ids, &mut v));
            let tempo = ui.add(InkButton::new("Match song tempo").dropdown());
            Popup::menu(&tempo).show(|ui| {
                let bpm = v
                    .bpm
                    .or(c.time.source_bpm)
                    .or_else(|| v.analysis.get()?.bpm)
                    .unwrap_or(self.project.bpm);
                let mut value = bpm;
                ui.horizontal(|ui| {
                    if ui.ink_small_button("Half").clicked() {
                        value *= 0.5
                    }
                    ui.add(number_key(
                        DragValue::new(&mut value).range(30.0..=300.).suffix(" BPM"),
                    ));
                    if ui.ink_small_button("Double").clicked() {
                        value *= 2.
                    }
                });
                if value != bpm {
                    v.bpm = Some(value.clamp(30., 300.));
                    if draft.time.source_bpm.is_some() {
                        draft.time.source_bpm = v.bpm
                    }
                }
                if let Some(t) = v.analysis.get() {
                    if let Some(d) = t.bpm {
                        if ui
                            .ink_small_button(format!("Use detected · {d:.1}"))
                            .clicked()
                        {
                            v.bpm = Some(d);
                            if draft.time.source_bpm.is_some() {
                                draft.time.source_bpm = v.bpm
                            }
                        }
                    } else {
                        label(ui, "No clear pulse")
                    }
                } else {
                    label(ui, "Detecting tempo…")
                }
                let mut follow = c.time.source_bpm.is_some();
                if ui.add(switch(&mut follow, "Follow tempo", MINT)).changed() {
                    draft.time.source_bpm = follow.then_some(bpm);
                    draft.time.markers.clear()
                }
                if menu::clicked(ui, "Match once") {
                    draft.time = Treatment {
                        stretch: bpm / self.project.clock().bpm_at(c.start.into()) as f32,
                        source_bpm: None,
                        markers: Default::default(),
                        ..draft.time.clone()
                    };
                }
                ui.horizontal(|ui| {
                    ui.add(number_key(
                        DragValue::new(&mut v.bars).range(1..=1024).suffix(" bars"),
                    ));
                    if menu::clicked(ui, "Fit") {
                        self.arrange_edit(|p| edit::fit_bars(p, &ids, v.bars));
                    }
                });
            });
            let mode = ui.add(InkButton::new(format!("{:?}", draft.time.mode)).dropdown());
            Popup::menu(&mode).show(|ui| {
                for mode in [StretchMode::Music, StretchMode::Voice, StretchMode::Drums] {
                    if ui
                        .ink_selectable(draft.time.mode == mode, format!("{mode:?}"))
                        .clicked()
                    {
                        draft.time.mode = mode;
                        ui.close()
                    }
                }
            });
            ui.separator();
            ui.add(switch(&mut draft.reverse, "Reverse", ACCENT));
            ui.add(switch(&mut draft.repeat, "Repeat", MINT));
        });
        if old_zoom != v.zoom {
            let w = ui.available_width();
            v.offset = zoom::anchored(
                v.offset,
                w,
                (self.beat - c.start) / c.length * (w * old_zoom - 14.),
                (w * v.zoom - 14.) / (w * old_zoom - 14.).max(1.),
            );
        }
        wave::show(ui, self, &c, &mut v, id, &sample);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 5.;
            let roomy = ui.available_width()
                > if draft.time.formant.is_some() || draft.loop_region.is_some() {
                    1650.
                } else {
                    1360.
                };
            if !roomy {
                let groups = ["Pitch & time", "Level & fades", "Loop"];
                if ui.available_width() < 890. {
                    ui.ink_menu_button(groups[v.group], |ui| {
                        for (i, g) in groups.into_iter().enumerate() {
                            if ui.ink_selectable_value(&mut v.group, i, g).clicked() {
                                ui.close()
                            }
                        }
                    });
                } else {
                    for (i, g) in groups.into_iter().enumerate() {
                        ui.ink_selectable_value(&mut v.group, i, g);
                    }
                }
                ui.separator();
            }
            if roomy || v.group == 0 {
                let mut stretch = draft.time.stretch * 100.;
                if number(ui, "Stretch ", &mut stretch, 12.5..=800., 1., 100., "%") {
                    draft.time.stretch = stretch / 100.;
                    draft.time.source_bpm = None;
                    draft.time.markers.clear()
                }
                number(
                    ui,
                    "Pitch ",
                    &mut draft.time.pitch,
                    -24.0..=24.,
                    0.1,
                    0.,
                    " st",
                );
                let mut keep = draft.time.formant.is_some();
                if ui
                    .add(switch(&mut keep, "Keep voice character", MINT))
                    .changed()
                {
                    draft.time.formant = keep.then_some(0.)
                }
                if let Some(x) = &mut draft.time.formant {
                    number(ui, "Formant ", x, -12.0..=12., 0.1, 0., "");
                }
                number(
                    ui,
                    "Varispeed ",
                    &mut draft.semitones,
                    -36.0..=36.,
                    0.1,
                    0.,
                    " st",
                );
            }
            if roomy {
                ui.separator();
            }
            if roomy || v.group == 1 {
                number(ui, "Gain ", &mut draft.gain_db, -60.0..=12., 0.1, 0., " dB");
                for (name, x) in [
                    ("Offset ", &mut draft.offset),
                    ("Fade in ", &mut draft.fade_in),
                    ("Fade out ", &mut draft.fade_out),
                ] {
                    number(ui, name, x, 0.0..=8192., 0.005, 0., " s");
                }
            }
            if roomy {
                ui.separator();
            }
            if roomy || v.group == 2 {
                let mut region = draft.loop_region.is_some();
                if ui.add(switch(&mut region, "Loop region", MINT)).changed() {
                    draft.loop_region = region.then_some(LoopRegion {
                        start: 0.,
                        end: sample.seconds(),
                        crossfade: 0.,
                    });
                    if region {
                        draft.repeat = true
                    }
                }
                if let Some(l) = &mut draft.loop_region {
                    number(
                        ui,
                        "Crossfade ",
                        &mut l.crossfade,
                        0.0..=(l.end - l.start) / 2.,
                        0.001,
                        0.,
                        " s",
                    );
                }
            }
        });
        if draft != c {
            self.arrange_edit(|p| {
                let mut msg = String::new();
                macro_rules! apply {
                    ($field:ident,$op:ident) => {
                        if c.$field != draft.$field {
                            msg = edit::$op(p, &ids, false, draft.$field)?;
                        }
                    };
                }
                apply!(time, set_treatment);
                apply!(gain_db, set_gain);
                apply!(semitones, set_semitones);
                apply!(offset, set_offset);
                apply!(reverse, set_reverse);
                apply!(repeat, set_repeat);
                apply!(loop_region, set_loop_region);
                if (draft.fade_in, draft.fade_out) != (c.fade_in, c.fade_out) {
                    msg = edit::set_fades(p, &ids, false, draft.fade_in, draft.fade_out)?;
                }
                Ok(msg)
            });
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, v));
    }
}

fn number(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
    default: f32,
    suffix: &str,
) -> bool {
    let old = *value;
    if ui.available_size_before_wrap().x < 145. && ui.available_width() > 155. {
        ui.end_row();
    }
    let field = DragValue::new(&mut *value)
        .speed(speed)
        .range(range.clone())
        .prefix(name);
    let hit = ui.add(stepped_key(if suffix == " s" {
        field
            .custom_formatter(|v, _| units::seconds(v))
            .custom_parser(units::read_seconds)
    } else {
        field.suffix(suffix)
    }));
    if !hit.has_focus() {
        nudge(ui, &hit, value, *range.start(), *range.end(), speed);
    }
    value_menu(&hit, value, range, default);
    old != *value
}
