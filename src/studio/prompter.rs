//! Shared stage and recording lyrics display.
use super::*;
use crate::editor::cues::spread;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    size: f32,
    lines: usize,
    say: bool,
    pub(super) lead: i32,
    mirror: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            size: 52.,
            lines: 4,
            say: true,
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
        self.prompt.open = std::env::var("VIBE_VIEW").as_deref() == Ok("prompter");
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
                        InkButton::new(RichText::new(word).font(bold(30.)).color(PINK))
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
        Modal::new("prompter".into())
            .frame(Frame::NONE.fill(BASE).inner_margin(24.))
            .show(ctx, |ui| {
                let size = ctx.screen_rect().size() - vec2(48., 48.);
                ui.set_width(size.x);
                ui.set_min_height(size.y);
                ui.horizontal(|ui| {
                    ui.heading("Teleprompter");
                    ui.label(p.meter.position(self.beat));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.ink_button("Close").clicked() {
                            self.prompt.open = false;
                        }
                        ui.ink_menu_button("Display", |ui| {
                            ui.add(Slider::new(&mut opts.size, 26.0..=84.).text("Text size"));
                            ui.add(Slider::new(&mut opts.lines, 1..=4).text("Lines"));
                            ui.add(Slider::new(&mut opts.lead, -1000..=1000).text("Lead (ms)"));
                            ui.checkbox(&mut opts.say, "Pronunciation");
                            ui.checkbox(&mut opts.mirror, "Mirror glass");
                        });
                    });
                });
                let (r, _) = ui.allocate_exact_size(vec2(size.x, size.y - 88.), Sense::hover());
                range = stage(ui, r, p, beat, *opts);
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
                            InkButton::new(RichText::new("Record").color(PINK))
                                .min_size(vec2(94., 34.)),
                        )
                        .clicked();
                });
            });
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
    let gap = lines.get(n).is_some_and(|next| {
        n == 0 || {
            let end = lines[i]
                .end()
                .unwrap_or(lines[i].start + p.meter.signature_at(lines[i].start).length());
            beat >= end && p.meter.bars_between(end, next.start) > 2.
        }
    });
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
    let label = if gap {
        format!(
            "Next line in {}   {}",
            ((c.start - beat) / p.meter.signature_at(c.start).unit()).ceil() as i32,
            c.singer
        )
    } else {
        format!("{}     {}", section, c.singer)
    };
    text(
        &paint,
        r.center_top() + vec2(0., 8.),
        Align2::CENTER_TOP,
        label,
        14.,
        DIM,
    );
    if gap {
        for j in 0..4 {
            paint.circle_filled(
                r.center_top() + vec2((j as f32 - 1.5) * 14., 31.),
                3.,
                if (c.start - beat) / p.meter.signature_at(c.start).unit() <= 4. - j as f32 {
                    PINK
                } else {
                    BORDER
                },
            );
        }
    }
    let row = r.height() * 0.205;
    let shift = if gap || i == 0 || small {
        0.
    } else {
        (1. - (beat - c.start) / 0.4).clamp(0., 1.).powi(2)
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
        let size = o.size.clamp(26., 84.).min(row * 0.63) * if big { 1. } else { 0.64 };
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
                .map(|w| {
                    let g = paint.layout_no_wrap(
                        w.text.clone(),
                        if w.stress {
                            bold(size)
                        } else {
                            FontId::proportional(size)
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
                    (g, say, width, if w.joined { 0. } else { size * 0.27 })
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
        let mut x = r.center().x - total(&glyphs) * 0.5;
        for (w, (g, say, width, space)) in words.iter().zip(glyphs) {
            x += space;
            let center = pos2(x + width / 2., y);
            let pos = center - g.size() / 2.;
            let draw = |p: &Painter, pos: Pos2, g: std::sync::Arc<Galley>, color: Color32| {
                if !o.mirror {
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
                            v.pos.x = r.center().x * 2. - v.pos.x;
                        }
                        paint.with_clip_rect(mirrored).add(Shape::mesh(mesh));
                    }
                }
            };
            draw(&paint, pos, g.clone(), base);
            if big && !gap {
                let f = if l.words.is_empty() {
                    1.
                } else {
                    ((beat - l.start - w.start) / w.duration.max(0.01)).clamp(0., 1.)
                };
                if f > 0. {
                    let mut clip = paint.clip_rect();
                    clip.max.x = pos.x + g.size().x * f;
                    draw(&paint.with_clip_rect(clip), pos, g.clone(), PINK);
                }
            }
            if !say.is_empty() {
                draw(
                    &paint,
                    pos2(center.x - say.size().x / 2., y + g.size().y * 0.54),
                    say,
                    DIM,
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
    taps.back(&mut p);
    assert!(p.cues[0].words.is_empty());
    assert_eq!(p.cues[0].start, 3.);
}
