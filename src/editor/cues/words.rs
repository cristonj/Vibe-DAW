use super::*;

fn units(c: &Cue) -> Vec<Vec<Word>> {
    let mut groups: Vec<Vec<Word>> = vec![];
    for w in &c.words {
        if !w.joined || groups.is_empty() {
            groups.push(vec![]);
        }
        groups.last_mut().unwrap().push(w.clone());
    }
    groups
}
// Match whole words, keeping all syllables in each matched group.
pub(crate) fn reconcile(c: &mut Cue) {
    let old = units(c);
    let names: Vec<String> = old
        .iter()
        .map(|g| g.iter().map(|w| w.text.as_str()).collect())
        .collect();
    let new: Vec<_> = c.text.split_whitespace().collect();
    if new.len() > MAX_WORDS || new.iter().any(|w| w.len() > 256) {
        c.words.clear();
        return;
    }
    let mut dp = vec![vec![0u16; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            dp[i][j] = if names[i] == new[j] {
                1 + dp[i + 1][j + 1]
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out: Vec<Word> = vec![];
    while j < new.len() {
        if i < old.len() && names[i] == new[j] {
            out.extend_from_slice(&old[i]);
            i += 1;
        } else if i < old.len() && dp[i + 1][j] > dp[i][j + 1] {
            i += 1;
            continue;
        } else {
            let end = old.get(i).map_or(MAX_BEATS, |g| g[0].start);
            let start = out.last().map_or(0., |w| w.start + w.duration).min(end);
            out.push(Word {
                text: new[j].into(),
                start,
                duration: 0.25_f32.min(end - start),
                ..Default::default()
            });
        }
        j += 1;
    }
    if out.len() > MAX_WORDS {
        out.clear();
    }
    c.words = out.into();
}

pub(crate) fn spread(c: &mut Cue, len: f32, step: f32) {
    reconcile(c);
    let weight = |w: &Word| {
        w.text
            .split(|ch: char| !"aeiouyAEIOUY".contains(ch))
            .filter(|v| !v.is_empty())
            .count()
            .max(1) as f32
    };
    let total = c.words.iter().map(weight).sum::<f32>();
    let mut sum = 0.;
    let mut start = 0.;
    let n = c.words.len();
    for (i, w) in c.words.iter_mut().enumerate() {
        sum += weight(w);
        let raw = len * sum / total;
        let mut end = if i + 1 == n {
            len
        } else {
            (raw / step).round() * step
        };
        if i + 1 < n {
            let min = (len / n as f32).min(step).min(0.01);
            end = end.clamp(
                (start + min).min(len - min * (n - i - 1) as f32),
                len - min * (n - i - 1) as f32,
            );
        }
        w.start = start;
        w.duration = end - start;
        start = end;
    }
    c.length = len;
}

impl Studio {
    pub(super) fn word_lane(&mut self, ui: &mut Ui, c: &mut Cue, v: &mut Workspace) {
        let span = self
            .project
            .cues
            .iter()
            .filter(|x| x.lyric && x.start > c.start)
            .map(|x| x.start - c.start)
            .reduce(f32::min)
            .unwrap_or(2. * v.meter.signature_at(c.start).length());
        ui.horizontal_wrapped(|ui| {
            if ui.ink_button("Time words").clicked() {
                spread(c, span, self.snap.step());
            }
            if ui.ink_button("Tap along").clicked() {
                if c.words.is_empty() {
                    spread(c, span, self.snap.step());
                }
                self.begin_taps(c);
            }
            ui.label("Beats");
            ui.add(number_key(
                DragValue::new(&mut c.length)
                    .speed(0.05)
                    .range(0.0..=MAX_BEATS),
            ));
            ui.add(input_box(
                TextEdit::singleline(&mut c.singer)
                    .hint_text(RichText::new("Singer").color(DIM))
                    .desired_width(90.)
                    .char_limit(64),
                false,
            ));
        });
        if c.words.is_empty() {
            ui.weak("Time words to edit pronunciation, stress and melody.");
            return;
        }
        v.unit = v.unit.min(c.words.len() - 1);
        let len = (c.end().unwrap_or(c.start + span) - c.start).max(0.1);
        let width = ui.available_width().max(c.words.len() as f32 * 66.);
        ScrollArea::horizontal().id_salt("timing").show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(width, 54.), Sense::hover());
            let scale = width / len;
            let x = |b| r.left() + b * scale;
            let mut b = v.meter.bar_start(v.meter.bar_at(c.start));
            for _ in 0..1024 {
                if b > c.start + len {
                    break;
                }
                let xx = x(b - c.start);
                let bar = v.meter.bar_at(b);
                if b >= c.start {
                    line(
                        ui.painter(),
                        pos2(xx, r.top() + 15.),
                        pos2(xx, r.bottom()),
                        BORDER,
                    );
                    if v.meter.bar_start(bar) == b || scale > 44. {
                        text(
                            ui.painter(),
                            pos2(xx + 2., r.top()),
                            Align2::LEFT_TOP,
                            place(&v.meter, b),
                            11.,
                            DIM,
                        );
                    }
                }
                b += v.meter.signature_at(b).unit();
            }
            for i in 0..c.words.len() {
                let w = &c.words[i];
                let a = x(w.start);
                let z = x(w.start + w.duration).max(a + 5.);
                let block =
                    Rect::from_min_max(pos2(a, r.top() + 18.), pos2(z - 2., r.bottom() - 2.));
                let id = ui.id().with(("unit", i));
                let hit = ui.interact(block, id, Sense::click_and_drag());
                let pointer = hit.interact_pointer_pos().unwrap_or_default();
                let edge = |p: Pos2| {
                    if p.x < a + 6. {
                        -1i8
                    } else if p.x > z - 7. {
                        1
                    } else {
                        0
                    }
                };
                if hit.hovered() {
                    ui.ctx().set_cursor_icon(if edge(pointer) == 0 {
                        CursorIcon::Grab
                    } else {
                        CursorIcon::ResizeHorizontal
                    });
                }
                if hit.clicked() || hit.dragged() {
                    v.unit = i;
                }
                let active = i == v.unit;
                let face = if active {
                    brand_key(ui.painter(), &hit, block, 4.)
                } else {
                    let fill = if hit.hovered() {
                        RAISED.lerp_to_gamma(FG, 0.09)
                    } else {
                        RAISED
                    };
                    raised(
                        ui.painter(),
                        block,
                        CornerRadius::same(5),
                        fill,
                        hit.is_pointer_button_down_on(),
                    )
                };
                let p = ui.painter().with_clip_rect(block.intersect(ui.clip_rect()));
                let ink = if active { BASE } else { FG };
                let word = p.layout_no_wrap(w.text.clone(), bold(13.), ink);
                p.galley(row_origin(&p, &word, face.center()), word, ink);
                if hit.drag_started() {
                    let o = ui.input(|s| s.pointer.press_origin()).unwrap_or(pointer);
                    ui.data_mut(|d| d.insert_temp(id, (edge(o), o.x, w.start, w.duration, scale)));
                }
                if hit.dragged()
                    && let Some((side, origin, start, dur, zoom)) =
                        ui.data(|d| d.get_temp::<(i8, f32, f32, f32, f32)>(id))
                {
                    let delta = (pointer.x - origin) / zoom;
                    let adjust = |t: f32| {
                        if ui.input(|s| s.modifiers.alt) {
                            t
                        } else {
                            self.snap.snap(&v.meter, c.start, c.start + t) - c.start
                        }
                    };
                    let lo = if i == 0 { 0. } else { c.words[i - 1].start };
                    let hi = c.words.get(i + 1).map_or(MAX_BEATS, |w| w.start);
                    let w = &mut c.words[i];
                    if side == 1 {
                        w.duration = (adjust(start + dur + delta) - start).clamp(0.01, MAX_BEATS);
                    } else {
                        w.start = adjust(start + delta).clamp(
                            lo,
                            hi.min(if side < 0 {
                                (start + dur - 0.01).max(lo)
                            } else {
                                MAX_BEATS
                            }),
                        );
                        if side < 0 {
                            w.duration = start + dur - w.start;
                        }
                    }
                }
            }
            let xx = x(self.beat - c.start);
            if r.x_range().contains(xx) {
                line(
                    ui.painter(),
                    pos2(xx, r.top()),
                    pos2(xx, r.bottom()),
                    VIOLET,
                );
            }
        });
        let i = v.unit;
        let key = self.project.key_at(c.start).to_owned();
        let named = |n| pitch_name_in(n, &key);
        let count = c.words.len();
        let w = &mut c.words[i];
        ui.horizontal_wrapped(|ui| {
            ui.label("Say it like");
            ui.add(input_box(
                TextEdit::singleline(&mut w.say)
                    .desired_width(92.)
                    .hint_text(RichText::new("FY-uh").color(DIM))
                    .char_limit(64),
                false,
            ));
            ui.add(switch(&mut w.stress, "Stress", MINT));
            ui.ink_menu_button(
                w.pitch.map(named).unwrap_or_else(|| "Melody".into()),
                |ui| {
                    if ui.ink_button("Clear pitch").clicked() {
                        w.pitch = None;
                        ui.close();
                    }
                    for track in self
                        .project
                        .tracks
                        .iter()
                        .filter(|t| !matches!(t.sound, Sound::Audio | Sound::Drums))
                    {
                        let beat = c.start + w.start;
                        let pitch = track
                            .clips
                            .iter()
                            .filter(|a| !a.muted && beat >= a.start && beat < a.end())
                            .flat_map(|a| {
                                a.notes.iter().filter(move |n| {
                                    let d = beat - a.start - n.start;
                                    d >= 0. && d < n.duration
                                })
                            })
                            .map(|n| n.pitch)
                            .max();
                        if ui
                            .add_enabled(
                                pitch.is_some(),
                                InkButton::new(format!(
                                    "{}  {}",
                                    track.name,
                                    pitch.map(named).unwrap_or_default()
                                )),
                            )
                            .clicked()
                        {
                            w.pitch = pitch;
                            ui.close();
                        }
                    }
                },
            );
        });
        ui.horizontal_wrapped(|ui| {
            let w = &mut c.words[i];
            let n = w.text.chars().count();
            if n > 1 && count < MAX_WORDS {
                ui.label("After");
                ui.add(number_key(DragValue::new(&mut v.split).range(1..=n - 1)));
                if ui.ink_button("Split syllable").clicked() {
                    let at = w
                        .text
                        .char_indices()
                        .nth(v.split.clamp(1, n - 1))
                        .unwrap()
                        .0;
                    let tail = w.text.split_off(at);
                    w.duration *= 0.5;
                    let next = Word {
                        text: tail,
                        joined: true,
                        start: (w.start + w.duration).min(MAX_BEATS),
                        duration: w.duration.min(MAX_BEATS - w.start),
                        ..Default::default()
                    };
                    c.words.insert(i + 1, next);
                    v.unit += 1;
                }
            }
            if i > 0 && c.words[i].joined && ui.ink_button("Join previous").clicked() {
                let tail = c.words.remove(i);
                let head = &mut c.words[i - 1];
                head.text.push_str(&tail.text);
                head.duration = tail.start + tail.duration - head.start;
                v.unit -= 1;
            }
            ui.weak("Alt to drag freely");
        });
    }
}
