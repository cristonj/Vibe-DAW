use super::*;
use crate::{
    dsp::analysis,
    edit,
    editor::audio::work::{self, Reads},
    files::Sample,
};

fn detect(s: &Sample, start: f32, end: f32) -> u8 {
    let first = (start * s.rate as f32) as usize;
    let last = if end > 0. {
        (end * s.rate as f32) as usize
    } else {
        s.frames.len()
    };
    let frames = s
        .frames
        .get(first..last.min(s.frames.len()).min(first + 2 * s.rate as usize))
        .unwrap_or_default();
    let mut notes: Vec<_> = analysis::pitch(frames, s.rate)
        .iter()
        .filter_map(|p| p.midi)
        .collect();
    notes.sort_by(f32::total_cmp);
    notes
        .get(notes.len() / 2)
        .copied()
        .unwrap_or(60.)
        .round()
        .clamp(0., 127.) as u8
}
fn add_zone(
    p: &mut Project,
    i: usize,
    index: usize,
    start: f32,
    end: f32,
    name: &str,
) -> Result<()> {
    let root = detect(&p.samples[index], start, end);
    let mut prev = p.tracks[i].sampler.take().unwrap_or_default();
    edit::sampler(p, i, "Sampler", &[(index, root)])?;
    let mut z = p.tracks[i].sampler.take().unwrap().zones.remove(0);
    z.start = start;
    z.end = end;
    z.name = name.chars().take(60).collect();
    prev.zones.push(z);
    p.tracks[i].sampler = Some(prev);
    remap_zones(p, i)
}
fn remap_zones(p: &mut Project, i: usize) -> Result<()> {
    let mut prev = p.tracks[i].sampler.take().unwrap_or_default();
    prev.zones.sort_by_key(|z| z.root);
    let roots: Vec<_> = prev.zones.iter().map(|z| (z.sample, z.root)).collect();
    edit::sampler(p, i, &prev.name, &roots)?;
    for (z, new) in prev
        .zones
        .iter_mut()
        .zip(&p.tracks[i].sampler.as_ref().unwrap().zones)
    {
        z.low = new.low;
        z.high = new.high;
        z.velocity_low = new.velocity_low;
        z.velocity_high = new.velocity_high;
    }
    p.tracks[i].sampler = Some(prev);
    Ok(())
}
fn keys(ui: &mut Ui, zones: &mut [Zone], selected: &mut usize, key_name: &str) -> Option<u8> {
    let (r, above) = {
        // The zones, when there are any, are above the keys.
        let above = if zones.is_empty() { 4. } else { 53. };
        let size = vec2(ui.available_width(), above + 47.);
        (ui.allocate_exact_size(size, Sense::hover()).0, above)
    };
    let p = ui.painter_at(r);
    let r = r.shrink2(vec2(6., 0.));
    p.rect_filled(r, 4., BASE);
    let w = r.width() / 128.;
    let x = |n: u8| r.left() + n as f32 * w;
    let key = |pos: Pos2| ((pos.x - r.left()) / w).clamp(0., 127.) as u8;
    for (i, z) in zones.iter().enumerate() {
        let area = Rect::from_min_max(
            pos2(x(z.low), r.top() + 12. + (1. - z.velocity_high) * 36.),
            pos2(x(z.high) + w, r.top() + 12. + (1. - z.velocity_low) * 36.),
        );
        p.rect_filled(
            area.shrink(0.4),
            1.,
            if i == *selected {
                MINT.gamma_multiply(0.6)
            } else {
                RAISED
            },
        );
        if ui
            .interact(area, ui.id().with(("zone", i)), Sense::click())
            .clicked()
        {
            *selected = i;
        }
    }
    if let Some(z) = zones.get_mut(*selected) {
        for (i, n) in [&mut z.low, &mut z.root, &mut z.high]
            .into_iter()
            .enumerate()
        {
            let at = pos2(x(*n) + w * 0.5, r.top() + [17., 6., 43.][i]);
            let hit = ui
                .interact(
                    Rect::from_center_size(at, vec2(22., 18.)),
                    ui.id().with(("key handle", i)),
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            let size = if hit.hovered() || hit.dragged() {
                7.
            } else {
                6.
            };
            p.circle_filled(at, size, if i == 1 { AMBER } else { FG });
            let name = ["Lowest key", "Root", "Highest key"][i];
            let hit = hit.on_hover_text(format!("{name} · {}", pitch_name_in(*n, key_name)));
            if hit.dragged()
                && let Some(pos) = hit.interact_pointer_pos()
            {
                *n = key(pos);
            }
        }
        z.high = z.high.max(z.low);
    }
    let kb = Rect::from_min_max(r.left_top() + vec2(0., above), r.max);
    for n in 0..128 {
        let dark = matches!(n % 12, 1 | 3 | 6 | 8 | 10);
        let rect = Rect::from_min_size(pos2(x(n), kb.top()), vec2(w - 0.5, kb.height() - 14.));
        p.rect_filled(rect, 0., if dark { PANEL } else { FG });
        if n % 12 == 0 {
            text(
                &p,
                rect.center_bottom() + vec2(if n == 0 { 5. } else { 0. }, 13.),
                Align2::CENTER_BOTTOM,
                format!("C{}", n as i16 / 12 - 1),
                10.,
                DIM,
            );
        }
    }
    let hit = ui.interact(kb, ui.id().with("audition"), Sense::click());
    hit.clicked()
        .then(|| key(hit.interact_pointer_pos().unwrap_or(kb.center())))
}
fn wave(ui: &mut Ui, s: &Sample, z: &mut Zone) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 114.), Sense::hover());
    let p = ui.painter_at(r);
    let r = r.shrink2(vec2(6., 0.));
    p.rect_filled(r, 4., BASE);
    let len = s.seconds();
    let step = 1. / s.rate as f32;
    let x = |v: f32| r.left() + v / len * r.width();
    let mut end = if z.end == 0. { len } else { z.end };
    let mut bounds = Rect::from_min_max(pos2(x(z.start), r.top()), pos2(x(end), r.bottom()));
    p.rect_filled(bounds, 0., MINT.gamma_multiply(0.09));
    if let Some(l) = z.looped {
        bounds.set_left(x(l.start));
        bounds.set_right(x(l.end));
        p.rect_filled(bounds, 0., AMBER.gamma_multiply(0.15));
    }
    let cols = r.width() as usize;
    for j in 0..cols {
        let peak = s.peak(j * s.frames.len() / cols, (j + 1) * s.frames.len() / cols);
        let pos = pos2(r.left() + j as f32, r.center().y);
        let d = vec2(0., peak.min(1.) * 42.);
        line(&p, pos - d, pos + d, MINT);
    }
    let handle = |name: &str, v: &mut f32, y: f32, c: Color32| {
        let at = pos2(x(*v), r.top() + y);
        line(&p, pos2(at.x, r.top()), pos2(at.x, r.bottom()), c);
        let h = ui
            .interact(
                Rect::from_center_size(at, vec2(22., 24.)),
                ui.id().with(name),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text(name);
        p.circle_filled(at, if h.hovered() || h.dragged() { 7. } else { 6. }, c);
        if h.dragged()
            && let Some(pos) = h.interact_pointer_pos()
        {
            *v = ((pos.x - r.left()) / r.width()).clamp(0., 1.) * len;
        }
    };
    handle("Slice start", &mut z.start, 9., FG);
    handle("Slice end", &mut end, 9., FG);
    z.start = z.start.min((len - step).max(0.));
    end = end.max(z.start + step).min(len);
    if end != len || z.end != 0. {
        z.end = end;
    }
    if let Some(l) = &mut z.looped {
        handle("Loop start", &mut l.start, 103., AMBER);
        handle("Loop end", &mut l.end, 103., AMBER);
        l.start = l.start.clamp(z.start, (end - step).max(z.start));
        l.end = l.end.max(l.start + step).min(end);
        let mut fade = l.end - l.crossfade;
        handle("Loop crossfade", &mut fade, 78., FG);
        l.crossfade = (l.end - fade).clamp(0., (l.end - l.start) * 0.5);
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{:.3} - {:.3} s", z.start, end));
        let mut on = z.looped.is_some();
        if ui.add(switch(&mut on, "Loop", MINT)).changed() {
            z.looped = on.then_some(LoopRegion {
                start: z.start,
                end,
                crossfade: 0.,
            });
        }
        if let Some(l) = &mut z.looped {
            ui.label(format!(
                "{:.3} - {:.3} s    Fade {:.3} s",
                l.start, l.end, l.crossfade
            ));
        }
    });
}
fn values(ui: &mut Ui, fields: &mut [(&str, &mut f32, f32, f32)]) {
    parameter_grid(ui, |span| (span / 1000.).min(0.05), fields);
}
/// A pitch shown and typed as a note, such as F#3.
fn pitch_drag<'a>(pitch: &'a mut u8, key: &'a str) -> DragValue<'a> {
    DragValue::new(pitch)
        .speed(0.1)
        .custom_formatter(|n, _| pitch_name_in(n as u8, key))
        .custom_parser(|text| parse_pitch(text).map(f64::from))
}
/// What a recording is called: by its first clip, or else by its number.
fn sample_names(p: &Project) -> Vec<String> {
    let mut names = vec![String::new(); p.samples.len()];
    for c in p.tracks.iter().flat_map(|t| &t.clips) {
        if let Some(name) = c.sample.and_then(|j| names.get_mut(j))
            && name.is_empty()
        {
            name.clone_from(&c.name);
        }
    }
    let zones = p.tracks.iter().filter_map(|t| t.sampler.as_ref());
    for z in zones.flat_map(|s| &s.zones) {
        if let Some(name) = names.get_mut(z.sample)
            && name.is_empty()
        {
            name.clone_from(&z.name);
        }
    }
    for (j, name) in names.iter_mut().enumerate() {
        if name.is_empty() {
            *name = format!("Sample {}", j + 1);
        }
    }
    names
}
/// The built-in voice's presets and controls.
fn tone_controls(ui: &mut Ui, t: &mut Track) {
    let Some(plain) = Tone::of(t.sound) else {
        return;
    };
    let mut tone = t.tone.unwrap_or(plain);
    let named = Tone::presets(t.sound).find(|p| p.1 == tone);
    let now = match named {
        Some((name, _)) => name,
        None if tone == plain => "Original",
        None => "Your own",
    };
    ui.separator();
    ui.horizontal(|ui| {
        label(ui, "Sound");
        crate::mixer::chooser(ui, now, 150., |ui| {
            let all = std::iter::once(("Original", plain)).chain(Tone::presets(t.sound));
            for (name, preset) in all {
                if ui.ink_selectable(name == now, name).clicked() {
                    tone = preset;
                    ui.close();
                }
            }
        });
    });
    let (mut bright, time) = (tone.brightness * 100., Tone::TIME);
    values(
        ui,
        &mut [
            ("Attack s", &mut tone.attack, 0., time),
            ("Decay s", &mut tone.decay, 0.01, Tone::FALL),
            ("Release s", &mut tone.release, 0., time),
            ("Brightness %", &mut bright, 0., 100.),
            ("Detune cents", &mut tone.detune, 0., Tone::DETUNE),
        ],
    );
    if bright != tone.brightness * 100. {
        tone.brightness = bright / 100.;
    }
    if tone != t.tone.unwrap_or(plain) {
        t.tone = (tone != plain).then_some(tone);
    }
}
fn switches(ui: &mut Ui, t: &mut Track, key: &str) {
    use Articulation::*;
    CollapsingHeader::new("VST 3 keyswitches")
        .default_open(true)
        .show(ui, |ui| {
            for a in [
                Normal, Staccato, Legato, Accent, Mute, Slide, Trill, Tremolo, Pizzicato,
            ] {
                ui.horizontal(|ui| {
                    let mut active = t.keyswitches.iter().any(|k| k.articulation == a);
                    if tick(ui, &mut active, format!("{a:?}")).changed() {
                        t.keyswitches.retain(|k| k.articulation != a);
                        if active {
                            t.keyswitches.push(Keyswitch {
                                articulation: a,
                                pitch: 24,
                            });
                        }
                    }
                    if let Some(k) = t.keyswitches.iter_mut().find(|k| k.articulation == a) {
                        ui.add(pitch_drag(&mut k.pitch, key).range(0..=127));
                    }
                });
            }
        });
}
enum Operation {
    Files,
    Pool(usize),
    Clip(edit::ClipId),
    Slice(edit::ClipId, Option<f32>),
    Map,
}
impl Studio {
    pub(crate) fn instrument_window(&mut self, ctx: &Context) {
        let bar = self.project.meter.signature_at(self.cursor_beat()).length();
        let panel = &mut self.inserts.panel;
        let state = &mut self.floating.instrument;
        if let Some(id) = panel.instrument.take()
            && let Some(t) = self
                .project
                .tracks
                .iter_mut()
                .find(|t| t.channel_id() == id)
        {
            state.bind(t);
            state.collapsed = false;
        }
        if !state.open {
            return;
        }
        let Some(i) = state.track(&self.project) else {
            state.open = false;
            return;
        };
        let mut op = None;
        let mut audition = None;
        let selected = self.clip.map(|j| (self.track, j));
        let clips: Vec<_> = self.project.tracks[i]
            .clips
            .iter()
            .enumerate()
            .filter(|(_, c)| c.sample.is_some())
            .map(|(j, c)| (j, c.name.clone()))
            .collect();
        let selected = selected.filter(|&(a, b)| {
            self.project
                .tracks
                .get(a)
                .and_then(|t| t.clips.get(b))
                .is_some_and(|c| c.sample.is_some())
        });
        let names = sample_names(&self.project);
        let song_key = self.project.key.clone();
        let t = &mut self.project.tracks[i];
        let title = format!(
            "Instrument   /   {}",
            t.name.chars().take(32).collect::<String>()
        );
        let height = match (t.sound, &t.sampler) {
            (Sound::Audio, _) => 165.,
            (_, None) if t.inserts.is_empty() => 270.,
            _ => 460.,
        };
        let window_id = Id::new(("instrument", t.channel_id()));
        let content = |ui: &mut Ui| {
            if t.sound == Sound::Audio {
                ui.heading("Slice clip to sampler");
                if clips.is_empty() {
                    ui.label("Add an audio clip first.");
                    return;
                }
                if let Some((a, b)) = selected
                    && a == i
                    && panel.source == usize::MAX
                {
                    panel.source = b;
                }
                if !clips.iter().any(|x| x.0 == panel.source) {
                    panel.source = clips[0].0;
                }
                crate::mixer::chooser(ui, &t.clips[panel.source].name, 260., |ui| {
                    for (j, name) in clips {
                        if ui
                            .add(InkButton::selectable(panel.source == j, &name).truncate())
                            .on_hover_text(&name)
                            .clicked()
                        {
                            panel.source = j;
                            ui.close();
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (label, grid) in [
                        ("Transients", None),
                        ("1/16", Some(0.25)),
                        ("1/8", Some(0.5)),
                        ("1/4", Some(1.)),
                        ("1 bar", Some(bar)),
                    ] {
                        if ui.add(InkButton::new(label)).clicked() {
                            op = Some(Operation::Slice((i, panel.source), grid));
                        }
                    }
                });
                return;
            }
            ui.horizontal_wrapped(|ui| {
                crate::mixer::chooser(
                    ui,
                    if t.sampler.is_some() {
                        "Sampler"
                    } else {
                        t.sound.name()
                    },
                    116.,
                    |ui| {
                        for sound in Sound::SYNTHS {
                            if ui
                                .ink_selectable(
                                    t.sampler.is_none() && t.sound == sound,
                                    sound.name(),
                                )
                                .clicked()
                            {
                                if t.sampler.is_some() || t.sound != sound {
                                    t.play(sound);
                                }
                                ui.close();
                            }
                        }
                        if ui.ink_selectable(t.sampler.is_some(), "Sampler").clicked() {
                            t.sampler.get_or_insert_with(Default::default);
                            ui.close();
                        }
                    },
                );
                if ui.add(InkButton::new("Add files")).clicked() {
                    op = Some(Operation::Files);
                }
                ui.ink_menu_button("Project samples", |ui| {
                    ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                        if self.project.samples.is_empty() {
                            ui.label("No project samples yet");
                        }
                        for (j, s) in self.project.samples.iter().enumerate() {
                            if menu_item(ui, &format!("{}    {:.2} s", names[j], s.seconds()), None)
                            {
                                op = Some(Operation::Pool(j));
                            }
                        }
                    });
                });
                if ui
                    .add_enabled(selected.is_some(), InkButton::new("Selected clip"))
                    .clicked()
                {
                    op = selected.map(Operation::Clip);
                }
            });
            if t.inserts.iter().any(|s| s.instrument) {
                switches(ui, t, &song_key);
                if let Some(slot) = t.inserts.iter_mut().find(|s| s.instrument) {
                    ui.add(switch(
                        &mut slot.bypass,
                        "Bypass VST 3 to hear built-in sound",
                        AMBER,
                    ));
                }
            }
            if t.sampler.is_none() {
                tone_controls(ui, t);
                audition = keys(ui, &mut [], &mut panel.zone, &song_key);
                ui.add_space(6.);
                label(
                    ui,
                    "Add a recording to play it instead. Its pitch is detected for you.",
                );
                return;
            }
            let Some(inst) = &mut t.sampler else { return };
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.add(switch(&mut inst.one_shot, "One-shot", MINT));
                values(
                    ui,
                    &mut [
                        ("Attack", &mut inst.attack, 0., 30.),
                        ("Decay", &mut inst.decay, 0., 30.),
                        ("Sustain", &mut inst.sustain, 0., 1.),
                        ("Release", &mut inst.release, 0., 30.),
                    ],
                );
            });
            if inst.zones.is_empty() {
                ui.label("Add a recording to map keys.");
                return;
            }
            panel.zone = panel.zone.min(inst.zones.len() - 1);
            ui.horizontal(|ui| {
                crate::mixer::chooser(
                    ui,
                    &format!("Zone {} of {}", panel.zone + 1, inst.zones.len()),
                    133.,
                    |ui| {
                        for (j, z) in inst.zones.iter().enumerate() {
                            ui.selectable_value(
                                &mut panel.zone,
                                j,
                                format!(
                                    "{}    {}    {}",
                                    j + 1,
                                    names[z.sample],
                                    pitch_name_in(z.root, &song_key)
                                ),
                            );
                        }
                    },
                );
                if ui.add(InkButton::new("Map by root")).clicked() {
                    op = Some(Operation::Map);
                }
                if ui.add(InkButton::new("Remove zone")).clicked() {
                    inst.zones.remove(panel.zone);
                    panel.zone = 0;
                }
            });
            if inst.zones.is_empty() {
                return;
            }
            ui.horizontal(|ui| {
                let z = &inst.zones[panel.zone];
                ui.add(Label::new(RichText::new(&names[z.sample]).strong()).truncate());
            });
            audition = keys(ui, &mut inst.zones, &mut panel.zone, &song_key);
            let z = &mut inst.zones[panel.zone];
            ui.horizontal_wrapped(|ui| {
                ui.label("Low");
                ui.add(pitch_drag(&mut z.low, &song_key).range(0..=z.high));
                ui.label("Root");
                ui.add(pitch_drag(&mut z.root, &song_key).range(0..=127));
                ui.label("High");
                ui.add(pitch_drag(&mut z.high, &song_key).range(z.low..=127));
            });
            let high = z.velocity_high;
            let low = z.velocity_low;
            values(
                ui,
                &mut [
                    ("Velocity min", &mut z.velocity_low, 0., high),
                    ("Velocity max", &mut z.velocity_high, low, 1.),
                ],
            );
            wave(ui, &self.project.samples[z.sample], z);
            values(
                ui,
                &mut [
                    ("Gain dB", &mut z.gain_db, -60., 24.),
                    ("Pan", &mut z.pan, -1., 1.),
                    ("Tune st", &mut z.tune, -48., 48.),
                ],
            );
        };
        crate::studio::floating_window(
            ctx,
            window_id,
            &title,
            state,
            vec2(590., height),
            false,
            content,
        );
        if let Some(op) = op {
            let files = matches!(op, Operation::Files)
                .then(|| picker::paths(ctx, Dialog::files().filter("Audio", library::AUDIO)));
            // Pads cut from a clip depend on it. Added files stand on their own.
            let clip = match op {
                Operation::Slice(id, _) | Operation::Clip(id) => {
                    Some(self.project.tracks[id.0].clips[id.1].id.0)
                }
                _ => None,
            };
            let reads = clip.map_or(Reads::Nothing, |id| Reads::Clips(vec![id]));
            work::start(self, "Preparing sampler", reads, None, move |p, _| {
                match op {
                    Operation::Files => {
                        let paths = files.map(|f| picker::chosen(&f)).unwrap_or_default();
                        if paths.is_empty() {
                            return Ok("Import cancelled".into());
                        }
                        for path in paths {
                            let (used_frames, _) = files::used_audio(p);
                            let remaining = files::MAX_FRAMES.saturating_sub(used_frames);
                            let s = Sample::decode(
                                files::read_limited(&path, files::MAX_FILE / 2)?,
                                remaining,
                            )?;
                            let n = files::push_or_reuse(p, s);
                            let name = path.file_stem().unwrap_or_default();
                            add_zone(p, i, n, 0., 0., &name.to_string_lossy())?;
                        }
                    }
                    Operation::Pool(j) => add_zone(p, i, j, 0., 0., "")?,
                    Operation::Map => remap_zones(p, i)?,
                    Operation::Slice(id, grid) => {
                        return edit::slice_sampler(
                            p,
                            id,
                            grid.map_or(edit::Slices::Transients, edit::Slices::Grid),
                        );
                    }
                    Operation::Clip(id) => {
                        let length = p.tracks[id.0].clips[id.1].length;
                        edit::slice_sampler(p, id, edit::Slices::Grid(length))?;
                        let track = p.tracks.pop().unwrap();
                        let z = &track.sampler.unwrap().zones[0];
                        add_zone(p, i, z.sample, z.start, z.end, "")?;
                    }
                }
                Ok("Sampler updated".into())
            });
        }
        if let Some(pitch) = audition
            && !self.playing
        {
            if self.player.is_none() {
                self.player = audio::Player::open().ok();
            }
            if let Some(player) = &self.player {
                let mut preview = Project {
                    samples: self.project.samples.clone(),
                    master_db: self.project.master_db,
                    ..Default::default()
                };
                let mut track = self.project.tracks[i].clone();
                track.routing = Routing::default();
                track.clips.clear();
                track.frozen = None;
                track.mute = false;
                track.disabled = false;
                let mut c = Clip::new("Preview", 0., 4.);
                c.add(pitch, 0., 1., 0.85);
                track.clips.push(c);
                preview.tracks = vec![track];
                player.update(&preview, 0., true);
            } else {
                self.status = "No audio device for preview".into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampler_maps_detected_roots_without_losing_slice_edits() {
        let mut p = Project::demo();
        let frames = (0..24000)
            .map(|n| [(std::f32::consts::TAU * 440. * n as f32 / 48000.).sin() * 0.5; 2])
            .collect();
        let j = p.samples.len();
        p.samples.push(Sample::from_frames(frames, 48000).unwrap());
        add_zone(&mut p, 0, j, 0.05, 0.4, "").unwrap();
        assert_eq!(sample_names(&p)[j], format!("Sample {}", j + 1));
        assert!(!p.needs_v5());
        let z = &mut p.tracks[0].sampler.as_mut().unwrap().zones[0];
        assert_eq!(z.root, 69);
        z.pan = 0.25;
        add_zone(&mut p, 0, j, 0., 0., "Kick 808").unwrap();
        assert_eq!(sample_names(&p)[j], "Kick 808");
        assert!(p.needs_v5(), "an older Vibe would refuse the name");
        let zones = &p.tracks[0].sampler.as_ref().unwrap().zones;
        assert_eq!(
            (zones[0].start, zones[0].end, zones[0].pan),
            (0.05, 0.4, 0.25)
        );
        assert!(zones[0].velocity_high < zones[1].velocity_low);
        p.validate().unwrap();
    }
}
