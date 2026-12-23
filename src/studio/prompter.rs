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
                spread(&mut c, 8., self.snap.step());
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
        if !ctx.wants_keyboard_input() && self.pressed(ctx, shortcuts::Command::Teleprompter) {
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
        if self.recording.open && !self.prompt.open {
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
                            .fill(ACCENT)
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
        let music = self.wordmark_music();
        let p = &self.project;
        let clock = p.clock();
        let mut prefs = self.producer.studio_prefs();
        let old = prefs.prompt;
        let opts = &mut prefs.prompt;
        let (anchor, elapsed) = self
            .player
            .as_ref()
            .filter(|_| self.playing)
            .and_then(audio::Player::audible_position)
            .unwrap_or((self.beat, 0.));
        let beat =
            clock.beat(clock.seconds(anchor as f64) + elapsed + opts.lead as f64 / 1000.) as f32;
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
                            self.wordmark.draw(ui, music);
                            ui.add_space(9.);
                            for (label, font, ink) in [
                                ("Teleprompter".to_owned(), bold(16.), FG),
                                (p.meter.position(self.beat), FontId::monospace(13.), DIM),
                            ] {
                                let g = ui.painter().layout_no_wrap(label, font, ink);
                                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                ui.painter().galley(
                                    ink_origin(&g, r.center(), Align::Center),
                                    g,
                                    ink,
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .ink_button("Back to studio")
                                    .on_hover_text("Esc")
                                    .clicked()
                                {
                                    self.prompt.open = false;
                                }
                                let display = tool(ui, Icon::Sliders, "Display settings");
                                Popup::menu(&display)
                                    .frame(glass_menu(ui))
                                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                                    .show(|ui| {
                                        ui.add(
                                            Slider::new(&mut opts.size, 26.0..=84.)
                                                .text("Text size"),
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
                                            Slider::new(&mut opts.lead, -1000..=1000)
                                                .text("Lead (ms)"),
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
                                                if tab(ui, name, opts.palette == idx as u8)
                                                    .clicked()
                                                {
                                                    opts.palette = idx as u8;
                                                }
                                            }
                                        });
                                        ui.add(switch(&mut opts.say, "Pronunciation", MINT));
                                        ui.add(switch(&mut opts.timing, "Syllable timing", MINT));
                                        ui.add(switch(&mut opts.count_rests, "Rest markers", MINT));
                                        ui.add(switch(&mut opts.glow, "Lyric glow", MINT));
                                        ui.add(switch(&mut opts.lift, "Motion", MINT));
                                        if ui.ink_button("Reset display").clicked() {
                                            *opts = Options::default();
                                        }
                                        ui.add(switch(&mut opts.mirror, "Mirror glass", MINT));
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
                    let looping = range
                        .is_some_and(|(_, s, e)| p.repeat && p.loop_start == s && p.loop_end == e);
                    ui.spacing_mut().item_spacing.x = 5.;
                    ui.add_space(((ui.available_width() - 230.) * 0.5).max(0.));
                    let controls = [
                        (Some(Icon::Start), "Previous line"),
                        if self.playing {
                            (Some(Icon::Stop), "Stop · Space")
                        } else {
                            (Some(Icon::Play), "Play · Space")
                        },
                        (Some(Icon::Next), "Next line"),
                        (
                            Some(Icon::Loop),
                            if looping {
                                "Turn off loop"
                            } else {
                                "Loop this line"
                            },
                        ),
                        (None, "Record audio"),
                    ];
                    for (i, (glyph, hint)) in controls.into_iter().enumerate() {
                        let enabled = matches!(i, 1 | 4) || range.is_some();
                        let (hit, at) = ui
                            .add_enabled_ui(enabled, |ui| {
                                let (r, hit) =
                                    ui.allocate_exact_size(vec2(42., 36.), Sense::click());
                                let face = if i == 1 {
                                    if self.playing {
                                        key_face(ui.painter(), r, &hit, ACCENT, true)
                                    } else {
                                        brand_key(ui.painter(), &hit, r.shrink2(vec2(0.7, 0.5)), 5.)
                                    }
                                } else {
                                    super::toolbar::cap(ui.painter(), r, &hit, i == 3 && looping)
                                };
                                (hit.on_hover_cursor(CursorIcon::PointingHand), face.center())
                            })
                            .inner;
                        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, hint));
                        if let Some(glyph) = glyph {
                            icon(
                                ui.painter(),
                                at,
                                glyph,
                                if !enabled {
                                    BORDER
                                } else if i == 1 {
                                    BASE
                                } else {
                                    FG
                                },
                            );
                        } else {
                            brand_dot(ui.painter(), hit.id, at, 7.);
                        }
                        if hit.on_hover_text(hint).clicked() {
                            if i == 4 {
                                record = true;
                            } else {
                                action = i + 1;
                            }
                        }
                    }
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
// Build a soft alpha mask from the actual glyph coverage once per word.
// Color is applied at draw time so motion never invalidates the cached blur.
fn glow(p: &Painter, mesh: &Mesh, slot: Id, key: Id, color: impl Fn(f32) -> Color32) {
    let scale = p.pixels_per_point();
    let bounds = mesh.calc_bounds();
    if !bounds.is_positive() {
        return;
    }
    let sigma = (bounds.height() * scale * 0.12).clamp(2., 18.);
    let rect = bounds.expand((sigma * 3.).ceil() / scale);
    let size = (rect.size() * scale).ceil();
    if size.x > 8192. || size.y > 1024. {
        return;
    }
    let ctx = p.ctx();
    // Reuse each word position across lines instead of retaining every lyric texture.
    let cached = ctx
        .data(|d| d.get_temp::<(Id, TextureHandle)>(slot))
        .and_then(|(id, tex)| (id == key).then_some(tex));
    let texture = cached.unwrap_or_else(|| {
        let mut mask = image::GrayImage::new(size.x as u32, size.y as u32);
        let atlas = ctx.fonts(|f| f.texture_atlas());
        {
            let guard = atlas.lock();
            let src = guard.image();
            let dims = vec2(src.width() as f32, src.height() as f32);
            for quad in mesh.vertices.as_chunks::<4>().0 {
                let uv = Rect::from_points(&quad.map(|v| v.uv));
                let bb = Rect::from_points(&quad.map(|v| v.pos));
                let origin = ((bb.min - rect.min) * scale).round();
                let tex = (uv.min.to_vec2() * dims).round();
                let extent = (uv.size() * dims).round();
                let reverse = quad[0].pos.x > quad[1].pos.x;
                for y in 0..extent.y as usize {
                    for x in 0..extent.x as usize {
                        let sx = tex.x as usize + x;
                        let sy = tex.y as usize + y;
                        if sx >= src.width() || sy >= src.height() {
                            continue;
                        }
                        let dx = if reverse {
                            extent.x as usize - 1 - x
                        } else {
                            x
                        };
                        if let Some(px) = mask.get_pixel_mut_checked(
                            origin.x as u32 + dx as u32,
                            origin.y as u32 + y as u32,
                        ) {
                            px[0] = px[0].max(src[(sx, sy)].a());
                        }
                    }
                }
            }
        }
        let blurred = image::imageops::fast_blur(&mask, sigma);
        let pixels = blurred
            .as_raw()
            .iter()
            .map(|&a| Color32::from_white_alpha(a))
            .collect();
        let tex = ctx.load_texture(
            "lyric halo",
            ColorImage::new([size.x as usize, size.y as usize], pixels),
            TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| d.insert_temp(slot, (key, tex.clone())));
        tex
    });
    tinted_mask(p, &texture, rect, |x| color(x).gamma_multiply(0.56));
}

fn release(c: &Cue, p: &Project) -> f32 {
    c.words
        .iter()
        .map(|w| c.start + w.start + w.duration)
        .reduce(f32::max)
        .unwrap_or_else(|| {
            c.end()
                .unwrap_or(c.start + p.meter.signature_at(c.start).length())
        })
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
// Count backwards from the entrance so a partial first pass still ends on time.
fn rest_cycles(
    start: f32,
    target: f32,
    beat: f32,
    unit: f32,
    capacity: usize,
) -> (usize, usize, Option<usize>) {
    let total = ((target - start) / unit).ceil().max(1.) as usize;
    let steps = total.min(capacity);
    let left = if (start..target).contains(&beat) {
        ((target - beat) / unit).ceil().max(1.) as usize
    } else {
        total
    };
    (
        steps,
        steps - 1 - (left - 1) % steps,
        (left > steps).then_some(left.div_ceil(steps)),
    )
}

fn slide(now: f64, start: f64, end: f64) -> f32 {
    let t = ((now - start) / (end - start).clamp(0.001, 0.18)).clamp(0., 1.) as f32;
    1. - t * t * (3. - 2. * t)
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
    let clock = p.clock();
    let now = clock.seconds(beat as f64);
    let mut advance = None;
    if n > 0
        && let Some(next) = lines.get(n)
    {
        let prev = lines[n - 1];
        let release = release(prev, p);
        let start = clock.seconds(release as f64);
        let space = clock.seconds(next.start as f64) - start;
        if next.start - release >= 0.5 {
            // Keep the countdown below the current lyric until the incoming swipe.
            let onset = start + space;
            advance = Some((onset - (space * 0.6).min(0.18), onset));
        }
    }
    let gap = lines.get(n).is_some_and(|l| pause == Some(l.start))
        && advance.is_none_or(|(time, _)| now >= time);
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
    let focus = r.center() - vec2(0., row * 0.10);
    if !small {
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
    // Finish a short transition before the next onset, even at high tempos.
    let shift = if !motion {
        0.
    } else if gap {
        advance.map_or(0., |(start, onset)| slide(now, start, onset))
    } else if i == 0 || c.start - release(lines[i - 1], p) >= 0.5 {
        0.
    } else {
        slide(
            now,
            clock.seconds(c.start as f64),
            clock.seconds(end as f64),
        )
    };
    let mut previous_bottom = None;
    let breath = pause.filter(|&at| at > c.start && at < end);
    for k in -1i32..=2 {
        if k == -1 && (o.lines < 4 || small) && shift == 0.
            || k > 0 && k as usize >= o.lines.clamp(1, 3)
            || small && k == 2
        {
            continue;
        }
        let Some(l) = lines.get((i as i32 + k) as usize) else {
            continue;
        };
        let distance = k as f32 + shift;
        let emphasis = (1. - distance.abs()).max(0.);
        let mut paint = paint.clone();
        if k == -1 && (o.lines < 4 || small) {
            paint.multiply_opacity(shift);
        } else if k == 0 && o.lines == 1 || k == 2 || k == 1 && (small || o.lines == 2) {
            paint.multiply_opacity(1. - shift);
        }
        let drift = if motion {
            brand_phase(ui.ctx(), Id::new(("lyric stage", i as i32 + k)))
        } else {
            0.
        };
        let color_at = |t: f32| o.color((t.clamp(0., 1.) - drift).abs());
        let y = focus.y + row * distance;
        let big = k == 0;
        let size = o.size.clamp(26., 84.).min(row * 0.51) * (0.60 + 0.40 * emphasis);
        let base = if k < 0 { DIM.gamma_multiply(0.55) } else { DIM }.lerp_to_gamma(FG, emphasis);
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
                            1 if emphasis > 0.5 || w.stress => bold(size),
                            _ => FontId::proportional(size),
                        },
                        base,
                    );
                    let say = paint.layout_no_wrap(
                        if o.say && emphasis > 0. {
                            w.say.clone()
                        } else {
                            String::new()
                        },
                        FontId::proportional(size * 0.44),
                        DIM,
                    );
                    let width = g.size().x.max(say.size().x * emphasis);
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
        let mut fitted = size;
        let mut glyphs = layout(size);
        let total = |gs: &[(std::sync::Arc<Galley>, std::sync::Arc<Galley>, f32, f32)]| {
            gs.iter().map(|g| g.2 + g.3).sum::<f32>()
        };
        if total(&glyphs) > r.width() {
            fitted = (size * r.width() / total(&glyphs)).max(8.);
            glyphs = layout(fitted);
        }
        // Measure actual font metrics, including pronunciation and the timing dot.
        // Keep the lower part of each row clear for the separator and next lyric.
        let extents = |glyphs: &[(std::sync::Arc<Galley>, std::sync::Arc<Galley>, f32, f32)]| {
            let height = glyphs.iter().map(|g| g.0.size().y).fold(0., f32::max);
            let tip = glyphs
                .iter()
                .filter(|g| !g.1.is_empty())
                .map(|g| g.1.size().y)
                .fold(0., f32::max);
            (height, tip)
        };
        let tip_gap = (row * 0.06).clamp(2., 8.);
        let (height, tip) = extents(&glyphs);
        // Keep a clear band below the pronunciation even at minimum spacing.
        let limit = row * 0.52 - tip_gap;
        if tip > 0. && height * 0.55 + tip > limit {
            glyphs = layout((fitted * limit / (height * 0.55 + tip)).max(8.));
        }
        let (lyric_height, tip) = extents(&glyphs);
        // The same separator travels with the lyrics before and after a pause.
        if o.count_rests && !(k == 1 && breath.is_some()) {
            let idx = (i as i32 + k) as usize;
            let from = if idx == 0 {
                0.
            } else {
                release(lines[idx - 1], p)
            };
            let internal =
                idx == i && (breath.is_some() || (pause == Some(end) && (o.lines == 1 || small)));
            let target = if internal { pause.unwrap() } else { l.start };
            let active = pause == Some(target);
            if (internal || target - from >= 0.5) && (!small || (active && k == 0)) {
                let mid = if internal {
                    y + row * 0.68
                } else if small {
                    r.top() + 9.
                } else {
                    let top = y - lyric_height / 2.;
                    let bottom = previous_bottom.unwrap_or(y - row + row * 0.18);
                    let offset = 0.50 - 0.18 * distance.clamp(0., 1.);
                    let preferred = y - row * offset;
                    let padding = ((top - bottom) * 0.5).clamp(0., (row * 0.14).clamp(8., 20.));
                    preferred.max(bottom + padding).min(top - padding)
                };
                let meter = p.meter.signature_at(beat.max(0.));
                let unit = meter.unit();
                let start = if internal {
                    l.words
                        .iter()
                        .filter(|w| l.start + w.start < target)
                        .map(|w| l.start + w.start + w.duration)
                        .fold(l.start, f32::max)
                } else {
                    from
                };
                let (steps, current, cycles) =
                    rest_cycles(start, target, beat, unit, if internal { 4 } else { 8 });
                let stride = ((r.width() - 54.) / steps as f32).clamp(5., 23.);
                if let Some(count) = cycles {
                    let label = format!("x{count}");
                    let font = bold((row * 0.14).clamp(10., 16.));
                    centered_text(
                        &paint,
                        pos2(focus.x + steps as f32 * stride / 2. + 20., mid),
                        &label,
                        font,
                        if active { FG } else { DIM },
                    );
                }
                for j in 0..steps {
                    let x = focus.x + (j as f32 - (steps - 1) as f32 / 2.) * stride;
                    let col =
                        if active {
                            color_at((j as f32 + 0.5) / steps as f32)
                                .gamma_multiply(if j == current { 1. } else { 0.45 })
                        } else {
                            DIM.gamma_multiply(0.34)
                        };
                    let h = if active && j == current { 4. } else { 2.5 };
                    paint.rect_filled(
                        Rect::from_center_size(pos2(x, mid), vec2(stride * 0.7, h)),
                        2.,
                        col,
                    );
                }
            }
        }
        previous_bottom = Some(
            y + lyric_height * 0.55
                + if tip > 0. {
                    tip_gap + tip
                } else if big && o.timing {
                    4.
                } else {
                    0.
                },
        );
        let line_width = total(&glyphs).max(1.);
        let left = r.center().x - line_width * 0.5;
        let mut x = left;
        for (word_index, (w, (g, say, width, space))) in words.iter().zip(glyphs).enumerate() {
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
                let g_width = g.size().x;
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
                        if gradient && o.glow && !small {
                            let key = Id::new((
                                "lyric glow",
                                &w.text,
                                g_width.to_bits(),
                                size.to_bits(),
                                o.mirror,
                                o.weight,
                                paint.pixels_per_point().to_bits(),
                            ));
                            glow(
                                &paint,
                                &mesh,
                                ui.id().with(("lyric mask", word_index)),
                                key,
                                |x| {
                                    let x = if o.mirror { r.center().x * 2. - x } else { x };
                                    color_at((x - left) / line_width).gamma_multiply(
                                        if active || l.words.is_empty() {
                                            1.
                                        } else {
                                            0.42
                                        },
                                    )
                                },
                            );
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
                    pos2(center.x - say.size().x / 2., baseline + tip_gap),
                    say,
                    if active {
                        accent.lerp_to_gamma(FG, 0.55)
                    } else {
                        DIM
                    }
                    .gamma_multiply(emphasis),
                    false,
                );
            }
            x += width;
        }
    }
    Some((prev, c.start, end))
}

#[test]
fn long_rests_finish_on_the_last_pass() {
    assert_eq!(rest_cycles(0., 17., 0., 1., 8), (8, 7, Some(3)));
    assert_eq!(rest_cycles(0., 17., 1., 1., 8), (8, 0, Some(2)));
    assert_eq!(rest_cycles(0., 17., 16.75, 1., 8), (8, 7, None));
    assert_eq!(rest_cycles(0., 4., 3.5, 0.5, 8), (8, 7, None));
    assert_eq!(slide(0.1, 0., 0.1), 0.);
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
