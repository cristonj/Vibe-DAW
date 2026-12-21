//! Shared stage and recording lyrics display.
use super::*;
use crate::editor::cues::spread;
use eframe::egui::emath::GuiRounding;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    size: f32,
    weight: u8,
    lines: usize,
    say: bool,
    timing: bool,
    count_rests: bool,
    glow: bool,
    spacing: f32,
    palette: u8,
    lift: bool,
    pub(super) lead: i32,
    mirror: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            size: 52.,
            weight: 1,
            lines: 4,
            say: true,
            timing: true,
            count_rests: true,
            glow: true,
            spacing: 1.,
            palette: 0,
            lift: true,
            lead: 0,
            mirror: false,
        }
    }
}
#[derive(Default)]
pub(crate) struct Prompt {
    pub(crate) open: bool,
    tap: Option<Taps>,
    sample: Option<(f32, f64)>,
}
#[derive(Default)]
struct Taps {
    queue: Vec<(usize, usize)>,
    at: usize,
    undo: Vec<Cue>,
    down: bool,
    nudge: i32,
}
impl Taps {
    fn stamp(&mut self, p: &mut Project, beat: f32, down: bool) {
        if down == self.down {
            return;
        }
        let Some(&(i, j)) = self.queue.get(self.at) else {
            return;
        };
        let clock = p.clock();
        let b = clock
            .beat(clock.seconds(beat as f64) + self.nudge as f64 / 1000.)
            .clamp(0., MAX_BEATS as f64) as f32;
        let c = &mut p.cues[i];
        if down {
            self.undo.push(c.clone());
            if c.words.is_empty() {
                spread(c, 8., 0.25);
            }
            if j == 0 {
                c.start = b;
            }
            let at = (b - c.start).max(if j == 0 { 0. } else { c.words[j - 1].start });
            c.words[j].start = at;
            for w in &mut c.words[j + 1..] {
                w.start = w.start.max(at);
            }
        } else {
            let w = &mut c.words[j];
            w.duration = (b - c.start - w.start).max(0.05);
            if j + 1 == c.words.len() {
                c.length = (b - c.start).max(0.05);
            }
            self.at += 1;
        }
        self.down = down;
    }
    fn back(&mut self, p: &mut Project) {
        if let Some(c) = self.undo.pop() {
            if !self.down {
                self.at -= 1;
            }
            self.down = false;
            p.cues[self.queue[self.at].0] = c;
        }
    }
}
impl Studio {
    pub(crate) fn play_from_line(&mut self, b: f32) {
        self.seek(b);
        if !self.playing && !cfg!(test) {
            self.play();
        }
    }
    pub(crate) fn begin_taps(&mut self, line: &Cue) {
        let mut lines: Vec<_> = self
            .project
            .cues
            .iter()
            .enumerate()
            .filter(|(_, c)| c.lyric && c.start >= line.start)
            .collect();
        lines.sort_by_key(|(i, c)| (c.start.to_bits(), *i != self.selected_cue));
        let mut taps = Taps::default();
        for (i, c) in lines {
            let mut c = if i == self.selected_cue {
                line.clone()
            } else {
                c.clone()
            };
            if c.words.is_empty() {
                spread(&mut c, 8., self.snap);
            }
            taps.queue.extend((0..c.words.len()).map(|j| (i, j)));
        }
        if taps.queue.is_empty() {
            return;
        }
        self.prompt.tap = Some(taps);
        self.play_from_line(
            (line.start - self.project.meter.signature_at(line.start).length()).max(0.),
        );
    }
    pub(super) fn prompt_keys(&mut self, ctx: &Context) -> bool {
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if let Some(t) = &mut self.prompt.tap {
            if key(Key::Escape) {
                self.prompt.tap = None;
                self.stop();
            } else if key(Key::Backspace) {
                t.back(&mut self.project);
            } else if ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        Event::Key {
                            key: Key::Space,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
            }) {
                key(Key::Space);
                t.stamp(&mut self.project, self.beat, true);
            } else if ctx.input(|i| i.key_released(Key::Space)) {
                t.stamp(&mut self.project, self.beat, false);
            }
            return true;
        }
        if !ctx.wants_keyboard_input() && key(Key::L) {
            self.prompt.open ^= true;
            return true;
        }
        if self.prompt.open {
            if key(Key::Escape) {
                self.prompt.open = false;
            } else if key(Key::Space) {
                self.play();
            }
            return true;
        }
        false
    }
    pub(super) fn lyric_example(&mut self) {
        self.project.cues.clear();
        self.dock = Dock::Cues;
        self.project.cues.push(Cue::new(0., "[Verse 1]", false));
        for (i, s) in [
            "One more side",
            "Let the needle find the groove",
            "Your shoes are by the door",
            "But they’re still keeping time",
        ]
        .iter()
        .enumerate()
        {
            let mut c = Cue::new(i as f32 * 8., *s, true);
            c.singer = "Lead".into();
            spread(&mut c, 8., 0.25);
            if i == 1 {
                c.words[2].say = "NEE-duhl".into();
                c.words[2].stress = true;
            }
            self.project.cues.push(c);
        }
        self.selected_cue = 2;
        self.beat = 11.25;
        self.prompt.open = matches!(
            std::env::var("VIBE_VIEW").as_deref(),
            Ok("prompter" | "rest")
        );
        if std::env::var("VIBE_VIEW").as_deref() == Ok("rest") {
            self.project.cues[1].length = 4.;
            self.project.cues[1].words.clear();
            self.beat = 5.25;
        }
        self.baseline = Some(self.project.clone());
    }
    pub(super) fn prompter_ui(&mut self, ctx: &Context) {
        if self.recording.open {
            return;
        }
        if let Some(t) = &mut self.prompt.tap {
            let mut done = false;
            Modal::new("tap timing".into()).show(ctx, |ui| {
                ui.set_width(410.);
                ui.horizontal(|ui| {
                    ui.heading("Tap along");
                    ui.label(self.project.meter.position(self.beat));
                });
                if let Some(&(i, j)) = t.queue.get(t.at) {
                    self.selected_cue = i;
                    let c = &self.project.cues[i];
                    ui.label(&c.text);
                    let word = c.words.get(j).map_or_else(
                        || c.text.split_whitespace().next().unwrap_or_default(),
                        |w| &w.text,
                    );
                    let hit = ui.add(
                        InkButton::new(RichText::new(word).font(bold(30.)).color(BASE))
                            .branded()
                            .min_size(vec2(410., 82.)),
                    );
                    if hit.is_pointer_button_down_on() {
                        t.stamp(&mut self.project, self.beat, true);
                    }
                    if ui.input(|s| s.pointer.primary_released()) && t.down {
                        t.stamp(&mut self.project, self.beat, false);
                    }
                } else {
                    ui.heading("All words timed");
                }
                ui.label("Press Space or hold the word for its duration.");
                ui.horizontal(|ui| {
                    ui.label("Nudge");
                    ui.add(DragValue::new(&mut t.nudge).range(-500..=500).suffix(" ms"));
                    if ui.ink_button("Undo tap").clicked() {
                        t.back(&mut self.project);
                    }
                    done = ui.ink_button("Done").clicked();
                });
            });
            if done {
                self.prompt.tap = None;
                self.stop();
            }
            return;
        }
        if !self.prompt.open {
            return;
        }
        let now = ctx.input(|i| i.time);
        let (last, when) = *self.prompt.sample.get_or_insert((self.beat, now));
        if last != self.beat || !self.playing {
            self.prompt.sample = Some((self.beat, now));
        }
        let project = if self.auditioning {
            self.producer.preview().unwrap_or(&self.project)
        } else {
            &self.project
        };
        let p = project;
        let clock = p.clock();
        let mut prefs = self.producer.studio_prefs();
        let old = prefs.prompt;
        let opts = &mut prefs.prompt;
        let elapsed = if self.playing && last == self.beat {
            (now - when).min(0.04)
        } else {
            0.
        };
        let beat =
            clock.beat(clock.seconds(self.beat as f64) + elapsed + opts.lead as f64 / 1000.) as f32;
        let mut record = false;
        let mut action = 0;
        let mut range = None;
        let mut close_window = false;
        Modal::new("prompter".into())
            .frame(Frame::NONE.fill(BASE))
            .show(ctx, |ui| {
                let size = ctx.screen_rect().size();
                ui.set_width(size.x);
                ui.set_min_height(size.y);
                let (bar, _) = ui.allocate_exact_size(vec2(size.x, 52.), Sense::hover());
                ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                    let caption = caption::Caption::new(ui, self.integrated_header);
                    let content = caption.content.shrink2(vec2(16., 0.));
                    let mut drag = content;
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(content)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.heading("Teleprompter");
                            ui.label(p.meter.position(self.beat));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.ink_button("Back to studio").clicked() {
                                    self.prompt.open = false;
                                }
                                ui.ink_menu_button("Display", |ui| {
                                    ui.add(
                                        Slider::new(&mut opts.size, 26.0..=84.).text("Text size"),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label("Weight");
                                        for (i, name) in
                                            ["Regular", "Semibold", "Bold"].iter().enumerate()
                                        {
                                            if tab(ui, name, opts.weight == i as u8).clicked() {
                                                opts.weight = i as u8;
                                            }
                                        }
                                    });
                                    ui.add(Slider::new(&mut opts.lines, 1..=4).text("Lines"));
                                    ui.add(
                                        Slider::new(&mut opts.lead, -1000..=1000).text("Lead (ms)"),
                                    );
                                    ui.add(
                                        Slider::new(&mut opts.spacing, 0.85..=1.08)
                                            .text("Line spacing"),
                                    );
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        for (idx, name) in
                                            ["Vibe", "Ocean", "White"].iter().enumerate()
                                        {
                                            if tab(ui, name, opts.palette == idx as u8).clicked() {
                                                opts.palette = idx as u8;
                                            }
                                        }
                                    });
                                    ui.checkbox(&mut opts.say, "Pronunciation");
                                    ui.checkbox(&mut opts.timing, "Syllable timing");
                                    ui.checkbox(&mut opts.count_rests, "Rest countdown");
                                    ui.checkbox(&mut opts.glow, "Stage lighting");
                                    ui.checkbox(&mut opts.lift, "Motion");
                                    if ui.ink_button("Reset display").clicked() {
                                        *opts = Options::default();
                                    }
                                    ui.checkbox(&mut opts.mirror, "Mirror glass");
                                });
                                drag.max.x = ui.available_rect_before_wrap().right();
                            });
                        },
                    );
                    close_window =
                        caption.controls(ui, self.integrated_header, drag, Rect::NOTHING);
                });
                let (r, _) = ui.allocate_exact_size(vec2(size.x, size.y - 120.), Sense::hover());
                range = stage(ui, r.shrink2(vec2(24., 0.)), p, beat, *opts);
                ui.horizontal(|ui| {
                    let width = 5. * 94. + 4. * ui.spacing().item_spacing.x;
                    ui.add_space(((ui.available_width() - width) * 0.5).max(0.));
                    for (i, name) in [
                        "Previous",
                        if self.playing { "Stop" } else { "Play" },
                        "Next",
                        if range.is_some_and(|(_, s, e)| {
                            p.repeat && p.loop_start == s && p.loop_end == e
                        }) {
                            "Loop off"
                        } else {
                            "Loop line"
                        },
                    ]
                    .iter()
                    .enumerate()
                    {
                        if ui
                            .add_enabled(
                                i == 1 || range.is_some() && (i != 3 || !self.auditioning),
                                InkButton::new(*name).min_size(vec2(94., 34.)),
                            )
                            .clicked()
                        {
                            action = i + 1;
                        }
                    }
                    record = ui
                        .add(
                            InkButton::new(RichText::new("Record").strong().color(BASE))
                                .branded()
                                .min_size(vec2(94., 34.)),
                        )
                        .clicked();
                });
            });
        if close_window && !self.recording.open && self.pending.is_none() {
            self.queue(Action::Close);
            return;
        }
        if record {
            self.open_recording();
        }
        if old != prefs.prompt {
            self.producer.set_studio_prefs(prefs);
        }
        if action == 2 {
            if self.playing {
                self.stop()
            } else {
                self.play()
            }
        } else if let Some((prev, start, end)) = range {
            match action {
                1 => self.seek(prev),
                3 => self.seek(end),
                4 => {
                    if self.project.repeat
                        && self.project.loop_start == start
                        && self.project.loop_end == end
                    {
                        self.project.repeat = false;
                        self.sync();
                        return;
                    }
                    if end > MAX_BEATS || end - start < 0.25 {
                        return;
                    }
                    self.project.loop_start = start;
                    self.project.loop_end = end;
                    self.project.repeat = true;
                    self.play_from_line(start);
                }
                _ => {}
            }
        }
    }
}

impl Options {
    fn color(self, t: f32) -> Color32 {
        let [a, b, c] = match self.palette {
            1 => [
                Color32::from_rgb(116, 143, 255),
                Color32::from_rgb(68, 225, 250),
                MINT,
            ],
            2 => [FG; 3],
            _ => return brand(t).lerp_to_gamma(FG, 0.16),
        };
        let t = t.clamp(0., 1.);
        let col = if t < 0.5 {
            a.lerp_to_gamma(b, t * 2.)
        } else {
            b.lerp_to_gamma(c, (t - 0.5) * 2.)
        };
        col.lerp_to_gamma(FG, 0.16)
    }
}
fn lighting(p: &Painter, center: Pos2, extent: Vec2, color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color.gamma_multiply(0.095));
    for j in 0..=48 {
        mesh.colored_vertex(
            center + Vec2::angled(j as f32 * std::f32::consts::TAU / 48.) * extent,
            Color32::TRANSPARENT,
        );
        if j > 0 {
            mesh.add_triangle(0, j, j + 1);
        }
    }
    p.add(mesh);
}
/// A rest begins after a timed release, including a breath inside a line.
/// Untimed lyrics only imply a pause after a full empty bar.
fn rest(c: &Cue, beat: f32, next: Option<f32>, bar: f32) -> Option<f32> {
    let mut release = c.start;
    let mut target = next;
    if c.words.is_empty() {
        release = c.end().unwrap_or(c.start + bar);
    } else {
        for w in &c.words {
            let at = c.start + w.start;
            if at > beat {
                target = Some(at);
                break;
            }
            release = release.max(at + w.duration);
        }
    }
    let target = target?;
    (beat >= release && target > beat && target - release >= 0.5).then_some(target)
}
pub(super) fn stage(
    ui: &Ui,
    r: Rect,
    p: &Project,
    beat: f32,
    o: Options,
) -> Option<(f32, f32, f32)> {
    let mut lines: Vec<_> = p
        .cues
        .iter()
        .filter(|c| c.lyric && !c.text.trim().is_empty())
        .collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    let paint = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    if lines.is_empty() {
        centered_text(
            &paint,
            r.center(),
            "Add lyrics in Notes & lyrics",
            bold(22.),
            DIM,
        );
        return None;
    }
    let n = lines.partition_point(|c| c.start <= beat);
    let mut i = n.saturating_sub(1);
    let pause = if n == 0 {
        Some(lines[0].start)
    } else {
        rest(
            lines[i],
            beat,
            lines.get(n).map(|c| c.start),
            p.meter.signature_at(lines[i].start).length(),
        )
    };
    let gap = lines.get(n).is_some_and(|l| pause == Some(l.start));
    if gap {
        i = n;
    }
    let c = lines[i];
    let prev = lines[i.saturating_sub(1)].start;
    let end = lines
        .get(i + 1)
        .map_or_else(|| c.end().unwrap_or(c.start + 8.), |x| x.start);
    let section = p
        .cues
        .iter()
        .filter(|s| !s.lyric && s.start <= c.start && s.text.starts_with('['))
        .max_by(|a, b| a.start.total_cmp(&b.start))
        .map_or("", |s| s.text.trim_matches(['[', ']']));
    let small = r.height() < 260.;
    let row = r.height() * 0.20 * o.spacing.clamp(0.85, 1.08);
    let focus = r.center() - vec2(0., row * 0.22);
    let drift = if o.lift { brand_phase(ui.ctx()) } else { 0. };
    let color_at = |t: f32| o.color((t.clamp(0., 1.) - drift).abs());
    if o.glow && !small {
        for j in 0..3 {
            lighting(
                &paint,
                focus + vec2((j as f32 - 1.) * r.width() * 0.19, 0.),
                vec2(r.width() * 0.36, row * 1.36),
                color_at(j as f32 / 2.),
            );
        }
    }
    let unit = p.meter.signature_at(c.start).unit();
    if let Some(at) = pause.filter(|_| o.count_rests) {
        let left = (at - beat) / unit;
        let count = left.ceil().max(1.) as usize;
        let at = if small {
            r.center_top() + vec2(0., 10.)
        } else {
            focus - vec2(0., row * 0.58)
        };
        let caption = format!(
            "REST    ·    {count} {}",
            if count == 1 { "BEAT" } else { "BEATS" }
        );
        centered_text(
            &paint,
            at,
            &caption,
            bold(if small { 12. } else { 16. }),
            color_at(0.85),
        );
        if !small {
            for j in 0..4 {
                let dot = at + vec2((j as f32 - 1.5) * 20., 22.);
                let active = count <= 4 - j;
                paint.circle_filled(
                    dot,
                    4.,
                    if active {
                        color_at(j as f32 / 3.)
                    } else {
                        BORDER
                    },
                );
            }
        }
    } else if !small {
        let caption = [section, &c.singer]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("   ·   ");
        centered_text(
            &paint,
            r.center_top() + vec2(0., 20.),
            &caption,
            bold(14.),
            DIM,
        );
    }
    let motion = o.lift && ui.style().animation_time > 0.;
    let shift = if gap
        || i == 0
        || small
        || !motion
        || lines[i - 1].end().is_some_and(|e| c.start - e >= 0.5)
    {
        0.
    } else {
        (1. - (beat - c.start) / 0.32).clamp(0., 1.).powi(3)
    };
    for k in -1i32..=2 {
        if k == -1 && (o.lines < 4 || small)
            || k > 0 && k as usize >= o.lines.clamp(1, 3)
            || small && k == 2
        {
            continue;
        }
        let Some(l) = lines.get((i as i32 + k) as usize) else {
            continue;
        };
        let y = r.center().y + row * (k as f32 + shift - 0.22);
        let big = k == 0;
        let size = o.size.clamp(26., 84.).min(row * 0.51) * if big { 1. } else { 0.60 };
        let base = if big {
            FG
        } else if k < 0 {
            DIM.gamma_multiply(0.55 + shift * 0.4)
        } else {
            DIM
        };
        let fallback = [Word {
            text: l.text.clone(),
            ..Default::default()
        }];
        let words = if l.words.is_empty() {
            &fallback[..]
        } else {
            &l.words[..]
        };
        let layout = |size: f32| {
            words
                .iter()
                .enumerate()
                .map(|(idx, w)| {
                    let g = paint.layout_no_wrap(
                        w.text.clone(),
                        match o.weight {
                            2 => FontId::new(size, FontFamily::Name("stage-bold".into())),
                            1 if big || w.stress => bold(size),
                            _ => FontId::proportional(size),
                        },
                        base,
                    );
                    let say = paint.layout_no_wrap(
                        if o.say && big {
                            w.say.clone()
                        } else {
                            String::new()
                        },
                        FontId::proportional(size * 0.44),
                        DIM,
                    );
                    let width = g.size().x.max(say.size().x);
                    (
                        g,
                        say,
                        width,
                        if idx == 0 || w.joined {
                            0.
                        } else {
                            size * 0.27
                        },
                    )
                })
                .collect::<Vec<_>>()
        };
        let mut glyphs = layout(size);
        let total = |gs: &[(std::sync::Arc<Galley>, std::sync::Arc<Galley>, f32, f32)]| {
            gs.iter().map(|g| g.2 + g.3).sum::<f32>()
        };
        if total(&glyphs) > r.width() {
            glyphs = layout((size * r.width() / total(&glyphs)).max(8.));
        }
        let line_width = total(&glyphs).max(1.);
        let left = r.center().x - line_width * 0.5;
        let mut x = left;
        for (w, (g, say, width, space)) in words.iter().zip(glyphs) {
            x += space;
            let elapsed = beat - l.start - w.start;
            let active =
                big && !gap && !l.words.is_empty() && elapsed >= 0. && elapsed < w.duration;
            let lift = if active && motion {
                (1. - elapsed / 0.18).max(0.).powi(2) * size * 0.055
            } else {
                0.
            };
            let center = pos2(x + width / 2., y - lift);
            let pos = (center - g.size() / 2.).round_to_pixels(ui.ctx().pixels_per_point());
            let draw = |p: &Painter,
                        pos: Pos2,
                        g: std::sync::Arc<Galley>,
                        color: Color32,
                        gradient: bool| {
                if !o.mirror && !gradient {
                    p.galley_with_override_text_color(pos, g, color);
                    return;
                }
                let shape = Shape::galley_with_override_text_color(pos, g, color);
                let clip = p.clip_rect();
                let mut mirrored = clip;
                mirrored.min.x = r.center().x * 2. - clip.right();
                mirrored.max.x = r.center().x * 2. - clip.left();
                for prim in ui.ctx().tessellate(
                    vec![epaint::ClippedShape {
                        clip_rect: clip,
                        shape,
                    }],
                    ui.ctx().pixels_per_point(),
                ) {
                    if let epaint::Primitive::Mesh(mut mesh) = prim.primitive {
                        for v in &mut mesh.vertices {
                            if gradient {
                                let shade = color_at((v.pos.x - left) / line_width);
                                v.color = if active || l.words.is_empty() {
                                    shade
                                } else {
                                    shade.gamma_multiply(0.78)
                                };
                            }
                            if o.mirror {
                                v.pos.x = r.center().x * 2. - v.pos.x;
                            }
                        }
                        // Reuse the colored glyphs so the halo follows each letter,
                        // including mirrored text and custom palettes.
                        if gradient && o.glow && !small && (active || l.words.is_empty()) {
                            let mut halo = mesh.clone();
                            for v in &mut halo.vertices {
                                v.color = v.color.gamma_multiply(0.038);
                            }
                            for i in 0..16 {
                                let a = i as f32 * std::f32::consts::TAU / 16.;
                                let mut layer = halo.clone();
                                layer.translate(
                                    Vec2::angled(a) * size * if i % 2 == 0 { 0.04 } else { 0.095 },
                                );
                                paint.add(Shape::mesh(layer));
                            }
                        }
                        paint
                            .with_clip_rect(if o.mirror { mirrored } else { clip })
                            .add(Shape::mesh(mesh));
                    }
                }
            };
            let sung = big && !gap && (l.words.is_empty() || elapsed >= 0.);
            draw(&paint, pos, g.clone(), base, sung);
            let accent = color_at((center.x - left) / line_width);
            let reflect = |val: f32| {
                if o.mirror {
                    r.center().x * 2. - val
                } else {
                    val
                }
            };
            let baseline = y + g.size().y * 0.55;
            if o.timing && big && !l.words.is_empty() {
                let start = x + 1.;
                let len = (width - 2.).max(1.);
                let bar = |amount: f32, thick: f32, ink: Color32| {
                    let a = pos2(reflect(start), baseline);
                    let b = pos2(reflect(start + len * amount), baseline);
                    paint.line_segment([a, b], Stroke::new(thick, ink));
                };
                bar(
                    1.,
                    if small { 1. } else { 2. },
                    if sung {
                        accent.gamma_multiply(0.42)
                    } else {
                        BORDER
                    },
                );
                if active {
                    let f = (elapsed / w.duration.max(0.001)).clamp(0., 1.);
                    bar(f, if small { 2. } else { 3. }, accent);
                    let dot = pos2(reflect(start + len * f), baseline);
                    paint.circle_filled(dot, if small { 2. } else { 4. }, FG);
                }
            }
            if !say.is_empty() {
                draw(
                    &paint,
                    pos2(
                        center.x - say.size().x / 2.,
                        baseline + if small { 2. } else { 8. },
                    ),
                    say,
                    if active {
                        accent.lerp_to_gamma(FG, 0.55)
                    } else {
                        DIM
                    },
                    false,
                );
            }
            x += width;
        }
    }
    Some((prev, c.start, end))
}

#[test]
fn tap_hold_and_undo() {
    let mut p = Project {
        cues: vec![Cue::new(3., "high tide", true)].into(),
        ..Default::default()
    };
    let mut taps = Taps {
        queue: vec![(0, 0), (0, 1)],
        ..Default::default()
    };
    taps.stamp(&mut p, 4., true);
    taps.stamp(&mut p, 5.5, false);
    assert_eq!(p.cues[0].words[0].duration, 1.5);
    assert_eq!(rest(&p.cues[0], 5., Some(7.), 4.), None);
    assert_eq!(
        rest(&p.cues[0], 5.75, Some(7.), 4.),
        Some(p.cues[0].start + p.cues[0].words[1].start)
    );
    taps.back(&mut p);
    assert!(p.cues[0].words.is_empty());
    assert_eq!(p.cues[0].start, 3.);
}
