use super::*;
use rfd::FileDialog;

fn paste(p: &Project, s: &str, mut beat: f32, bars: u32) -> Vec<Cue> {
    let mut out = vec![];
    for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let section = line.starts_with('[') && line.ends_with(']');
        out.push(Cue::new(beat, line, !section));
        if !section {
            let b = p.meter.bar_at(beat);
            beat += p.meter.bar_start(b + bars) - p.meter.bar_start(b);
        }
    }
    out
}
fn parse(p: &Project, s: &str) -> Vec<Cue> {
    let clock = p.clock();
    let time = |s: &str| -> Option<f32> {
        let (m, t) = s.split_once(':')?;
        let sec = m.parse::<u32>().ok()? as f64 * 60. + t.parse::<f64>().ok()?;
        (sec.is_finite() && sec >= 0.).then(|| clock.beat(sec) as f32)
    };
    let mut out = vec![];
    for line in s.trim_start_matches('\u{feff}').lines() {
        let Some((stamp, body)) = line
            .trim()
            .strip_prefix('[')
            .and_then(|l| l.split_once(']'))
        else {
            continue;
        };
        let Some(start) = time(stamp) else { continue };
        let mut c = Cue::new(start, "", true);
        let mut parts = body.split('<');
        c.text = parts.next().unwrap_or_default().to_owned();
        for tag in parts {
            let Some((stamp, part)) = tag.split_once('>') else {
                continue;
            };
            let Some(t) = time(stamp) else { continue };
            let at = (t - start).max(0.);
            if let Some(w) = c.words.last_mut() {
                w.duration = (at - w.start).max(0.);
            }
            let joined = !c.text.is_empty()
                && !c.text.ends_with(char::is_whitespace)
                && !part.starts_with(char::is_whitespace);
            c.text.push_str(part);
            if !part.trim().is_empty() {
                c.words.push(Word {
                    text: part.trim().into(),
                    start: at,
                    duration: 0.5,
                    joined,
                    ..Default::default()
                });
            }
        }
        c.text = c.text.trim().into();
        if !c.text.is_empty() {
            out.push(c);
        }
    }
    out
}
fn export(p: &Project, lrc: bool) -> String {
    let clock = p.clock();
    let tag = |b: f32| {
        let t = (clock.seconds(b as f64) * 100.).round() as u64;
        format!("{:02}:{:02}.{:02}", t / 6000, t / 100 % 60, t % 100)
    };
    let mut lines: Vec<_> = p.cues.iter().filter(|c| c.lyric).collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out = String::new();
    for c in lines {
        if lrc {
            out += &format!("[{}]", tag(c.start));
        }
        if lrc && !c.words.is_empty() {
            for (i, w) in c.words.iter().enumerate() {
                if i > 0 && !w.joined {
                    out.push(' ');
                }
                out += &format!("<{}>{}", tag(c.start + w.start), w.text);
            }
            let w = c.words.last().unwrap();
            out += &format!("<{}>", tag(c.start + w.start + w.duration));
        } else {
            out += &c.text;
        }
        out.push('\n');
    }
    out
}
impl Studio {
    pub(super) fn lyric_files(&mut self, ui: &Ui, v: &mut Workspace) {
        if !v.pasting {
            return;
        }
        let mut open = true;
        let mut add = None;
        Window::new("Paste lyrics")
            .open(&mut open)
            .collapsible(false)
            .default_width(430.)
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(0.96);
                let visuals = ui.visuals_mut();
                visuals.extreme_bg_color = Color32::from_black_alpha(100);
                visuals.widgets.noninteractive.bg_stroke =
                    Stroke::new(1_f32, Color32::from_white_alpha(32));
                visuals.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(19);
                visuals.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(35);
                visuals.widgets.active.weak_bg_fill = Color32::from_white_alpha(47);
                visuals.widgets.inactive.bg_stroke =
                    Stroke::new(1_f32, Color32::from_white_alpha(24));
                visuals.selection.stroke.color =
                    Color32::from_rgba_unmultiplied(185, 158, 255, 154);
                ui.label("One line per cue. Put section names in brackets.");
                ui.add(
                    TextEdit::multiline(&mut v.paste)
                        .margin(Margin::symmetric(11, 8))
                        .desired_rows(7)
                        .desired_width(f32::INFINITY)
                        .hint_text(RichText::new("[Verse]\nFirst line\nSecond line").color(DIM)),
                );
                ui.horizontal(|ui| {
                    if v.bars == 0 {
                        v.bars = 2;
                    }
                    ui.label("Bars per line");
                    ui.add(DragValue::new(&mut v.bars).range(1..=64));
                    if ui.ink_button("Add at playhead").clicked() {
                        add = Some(paste(&self.project, &v.paste, self.beat, v.bars));
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.ink_button("Import LRC").clicked()
                        && let Some(path) =
                            FileDialog::new().add_filter("Lyrics", &["lrc"]).pick_file()
                    {
                        match std::fs::read_to_string(path) {
                            Ok(s) => add = Some(parse(&self.project, &s)),
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                    for ext in ["lrc", "txt"] {
                        if ui.ink_button(format!("Export .{ext}")).clicked()
                            && let Some(path) = FileDialog::new()
                                .set_file_name(format!("lyrics.{ext}"))
                                .save_file()
                            && let Err(e) =
                                std::fs::write(path, export(&self.project, ext == "lrc"))
                        {
                            self.error = Some(e.to_string());
                        }
                    }
                });
            });
        if let Some(cues) = add {
            let mut draft = self.project.clone();
            let index = draft.cues.len();
            draft.cues.extend(cues);
            if draft.cues.len() == index
                || draft.cues.len() > CUE_LIMIT
                || draft.validate().is_err()
            {
                self.error = Some(
                    "Check lyric timestamps, line lengths and available project space.".into(),
                );
            } else {
                self.project = draft;
                self.selected_cue = index;
                v.paste.clear();
                open = false;
            }
        }
        v.pasting = open;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sections_and_words() {
        let mut p = Project::default();
        p.cues = paste(&p, "[Verse]\nFire tonight\nAgain", 4., 2).into();
        assert!(!p.cues[0].lyric);
        assert_eq!(p.cues[2].start, 12.);
        spread(&mut p.cues[1], 4., 0.25);
        let lines = parse(&p, &export(&p, true));
        assert_eq!(lines[0].text, "Fire tonight");
        assert_eq!(lines[0].words.len(), 2);
        assert!((lines[0].words[1].start - p.cues[1].words[1].start).abs() < 0.03);
    }
    #[test]
    fn keeps_timing() {
        let mut c = Cue::new(0., "so tomorrow", true);
        spread(&mut c, 8., 0.25);
        assert_eq!(c.words[1].start, 2.);
        c.words[1].say = "tom".into();
        c.text = "go tomorrow".into();
        words::reconcile(&mut c);
        assert_eq!(c.words[1].start, 2.);
        assert_eq!(c.words[1].say, "tom");
    }
}
