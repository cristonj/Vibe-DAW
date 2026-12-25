//! What a reply shows besides words: its checklist, a question to answer, what it changed in
//! the song and the messages waiting behind it.
use super::*;
use crate::producer::{
    actions::Action,
    board::{Progress, Question, Step},
};

/// The checklist, with the step in progress standing out.
pub(super) fn plan(ui: &mut Ui, steps: &[Step]) {
    if steps.is_empty() {
        return;
    }
    let done = steps.iter().filter(|s| s.status == Progress::Done).count();
    frame(Color32::from_white_alpha(8), 11, 8)
        .corner_radius(9.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.;
            label(ui, &format!("Plan  ·  {done} of {}", steps.len()));
            for s in steps {
                let ink = if s.status == Progress::Doing { FG } else { DIM };
                let font = FontId::proportional(13.);
                let room = (ui.available_width() - 24.).max(40.);
                let g = ui.painter().layout(s.step.clone(), font, ink, room);
                let (r, hit) = ui.allocate_exact_size(
                    vec2(ui.available_width(), g.size().y.max(19.)),
                    Sense::hover(),
                );
                let p = ui.painter();
                let mark = pos2(r.left() + 8., r.top() + 9.5);
                match s.status {
                    Progress::Done => icon(p, mark, Icon::Check, MINT),
                    Progress::Doing => {
                        p.circle_stroke(mark, 5., Stroke::new(1.5_f32, ACCENT));
                        p.circle_filled(mark, 2., ACCENT);
                    }
                    Progress::Todo => {
                        p.circle_stroke(mark, 5., Stroke::new(1.2_f32, DIM));
                    }
                }
                p.galley(r.left_top() + vec2(24., 1.), g, ink);
                let state = match s.status {
                    Progress::Done => "done",
                    Progress::Doing => "in progress",
                    Progress::Todo => "to do",
                };
                hit.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Label, true, format!("{}, {state}", s.step))
                });
            }
        });
}

/// Producer waits for this. Returns the answer once there is one.
pub(super) fn question(ui: &mut Ui, q: &Question, typed: &str) -> Option<String> {
    let mut answer = None;
    frame(BASE, 12, 10)
        .corner_radius(9.)
        .stroke(Stroke::new(1.0_f32, ACCENT))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.;
            ui.add(Label::new(title(&q.question, 14.)).wrap());
            for (i, option) in q.options.iter().enumerate() {
                let row = InkButton::new(option.as_str())
                    .min_size(vec2(ui.available_width(), 31.))
                    .right_text(RichText::new((i + 1).to_string()).size(11.).color(DIM))
                    .wrap();
                let key = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5][i.min(4)];
                let pressed = !ui.ctx().wants_keyboard_input()
                    && ui.input_mut(|k| k.consume_key(Modifiers::NONE, key));
                if ui.add(row).clicked() || pressed {
                    answer = Some(option.clone());
                }
            }
            label(
                ui,
                if typed.trim().is_empty() {
                    "Or type your own answer below."
                } else {
                    "Press Enter to answer with what you typed."
                },
            );
        });
    answer
}

/// Long counts with a comma between thousands.
fn grouped(figure: &str) -> String {
    if figure.len() < 4 || !figure.bytes().all(|b| b.is_ascii_digit()) {
        return figure.into();
    }
    let mut out = String::new();
    for (i, c) in figure.chars().enumerate() {
        if i > 0 && (figure.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A summary as figures and what they count. Older conversations hold "Tracks 3"
/// where newer ones hold "3 tracks".
fn facts(summary: &str) -> Vec<(String, String)> {
    let plural = |n: &str, one: &str| match n {
        "1" => one.to_owned(),
        _ => format!("{one}s"),
    };
    summary
        .split(" · ")
        .map(|part| {
            let counted = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
            let part = part
                .strip_prefix("Changed ")
                .filter(|p| counted(p))
                .unwrap_or(part);
            let words = part
                .split_once(' ')
                .filter(|w| counted(w.0) || counted(w.1));
            let Some((name, value)) = words else {
                return (String::new(), part.into());
            };
            if counted(name) {
                return (name.into(), value.into());
            }
            let one = match name {
                "Tracks" => "track",
                "Clips" => "clip",
                "Notes" => "note",
                "Cues" => "cue",
                "Tempo" => {
                    return (value.trim_end_matches(" BPM").into(), "BPM".into());
                }
                _ => return (String::new(), part.into()),
            };
            match value.split_once(" → ") {
                Some(("0", n)) => (n.into(), format!("new {}", plural(n, one))),
                Some(_) => (value.into(), format!("{one}s")),
                None => (value.into(), plural(value, one)),
            }
        })
        .collect()
}

/// A track's name beside its color.
fn chip(ui: &mut Ui, name: &str, ink: Color32) -> Response {
    let color = FG;
    let g = ui
        .painter()
        .layout_no_wrap(name.to_owned(), FontId::proportional(12.5), color);
    let dot = 15.;
    let (r, hit) = ui.allocate_exact_size(vec2(g.size().x + dot + 20., 26.), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let p = ui.painter();
    let lit = hit.hovered() || hit.has_focus();
    p.rect_filled(r, 6., Color32::from_white_alpha(if lit { 28 } else { 13 }));
    p.circle_filled(pos2(r.left() + 13., r.center().y), 3.5, ink);
    let at = r.left_center() + vec2(10. + dot, 0.);
    p.galley(ink_origin(&g, at, Align::Min), g, color);
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

/// What a reply changed in the song. Choosing a track goes there.
pub(super) fn changes(
    ui: &mut Ui,
    project: &Project,
    work: &conversations::Work,
    newest: bool,
    commands: &mut Vec<Action>,
    revert: &mut Option<u64>,
    history: &crate::model::History,
) {
    let Some(turn) = work.checkpoint else { return };
    ui.add_space(4.);
    frame(Color32::from_white_alpha(8), 14, 12)
        .corner_radius(9.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6., 12.);
            if let Some(summary) = &work.summary {
                let row = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 18.);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(14., 5.);
                    for (figure, what) in facts(summary) {
                        let mut line = text::LayoutJob::default();
                        let plain = |color| TextFormat::simple(FontId::proportional(13.), color);
                        if !figure.is_empty() {
                            line.append(&grouped(&figure), 0., TextFormat::simple(bold(13.), FG));
                            line.append(&format!(" {what}"), 0., plain(DIM));
                        } else {
                            line.append(&what, 0., plain(DIM));
                        }
                        line.wrap.max_width = f32::INFINITY;
                        ui.add(Label::new(line).extend());
                    }
                });
                ui.spacing_mut().interact_size.y = row;
            }
            // Keep the summary and transport visible even on a large mix pass.
            let all = ui.id().with(("changed tracks", turn));
            let open = ui.data(|d| d.get_temp(all).unwrap_or(false));
            if open {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6., 6.);
                    for region in &work.regions {
                        let Some(t) = project.tracks.get(region.track) else {
                            continue;
                        };
                        let ink = track_ink(tint(t.tint, color(region.track)));
                        let first = project.meter.bar_at(region.start);
                        let last = project.meter.bar_before(region.end).max(first);
                        let bars = if first == last {
                            format!("Bar {first}")
                        } else {
                            format!("Bars {first}–{last}")
                        };
                        if chip(ui, &t.name, ink)
                            .on_hover_text(format!("{bars} · Go there"))
                            .clicked()
                        {
                            let clip = t.clips.iter().position(|c| c.end() > region.start);
                            commands.push(Action::Select {
                                track: region.track,
                                clip,
                            });
                            commands.push(Action::Seek { beat: region.start });
                        }
                    }
                });
            }
            // The listening card under it has Keep and Discard instead.
            let by_ear = listen::decides(work, &history.versions);
            if by_ear && work.regions.is_empty() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                let key = |name: &str, i, ink| {
                    InkButton::new(name.to_owned())
                        .min_size(vec2(0., 28.))
                        .leading(i, ink)
                };
                let from = work.regions.iter().map(|r| r.start).min_by(f32::total_cmp);
                let to = work.regions.iter().map(|r| r.end).max_by(f32::total_cmp);
                if !by_ear
                    && let (Some(from), Some(to)) = (from, to)
                    && ui
                        .add(key("Listen", Icon::Play, FG))
                        .on_hover_text("Plays the part of the song this reply changed.")
                        .clicked()
                {
                    commands.push(Action::Play {
                        from: Some(from),
                        to: Some(to),
                        tracks: None,
                    });
                }
                if !by_ear && newest && history.newest_turn() == Some(turn) {
                    if ui
                        .add(key("Undo", Icon::Undo, FG))
                        .on_hover_text("Takes back everything this reply did, in one step.")
                        .clicked()
                    {
                        commands.push(Action::Undo);
                    }
                } else if !by_ear
                    && history.versions.turn(turn).is_some()
                    && ui
                        .add(key("Go back to this", Icon::History, FG))
                        .on_hover_text("Returns the song to how it was right after this reply. You can undo that too.")
                        .clicked()
                {
                    *revert = Some(turn);
                }
                if !work.regions.is_empty() {
                    let icon = if open { Icon::Expand } else { Icon::Collapse };
                    if ui.add(key("Details", icon, DIM))
                        .on_hover_text("Show or hide links to the changed tracks")
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(all, !open));
                    }
                }
            });
        });
}

#[test]
fn a_summary_reads_as_figures() {
    let said = |s| {
        let facts = facts(s).into_iter();
        facts.map(|(a, b)| format!("{a} {b}")).collect::<Vec<_>>()
    };
    assert_eq!(
        said("Tracks 13 · Clips 1 · Tempo 100 → 89 BPM · Cues 0 → 12"),
        ["13 tracks", "1 clip", "100 → 89 BPM", "12 new cues"]
    );
    assert_eq!(said("Cues 4 → 1"), ["4 → 1 cues"]);
    assert_eq!(
        said("Changed 1 track · 24 notes · Cues updated"),
        ["1 track", "24 notes", " Cues updated"]
    );
    assert_eq!(
        ["4454", "1234567", "89", "100 → 89"].map(grouped),
        ["4,454", "1,234,567", "89", "100 → 89"]
    );
    assert_eq!(said("Changed the song"), [" Changed the song"]);
}

/// Messages that send themselves in order. After a stop they wait for the next message.
pub(super) fn waiting(ui: &mut Ui, a: &mut Producer, selection: &controls::ContextSelection<'_>) {
    if a.followups.is_empty() {
        return;
    }
    let mut take = None;
    let mut now = None;
    let mut remove = None;
    let running = a.sending;
    ui.spacing_mut().item_spacing.y = 2.;
    label(
        ui,
        if running {
            "Up next"
        } else {
            "Paused  ·  Continues after your next message"
        },
    );
    for (i, (text, focus)) in a.followups.iter().enumerate().take(3) {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 1.;
                if tool(ui, Icon::Close, "Remove").clicked() {
                    remove = Some(i);
                }
                if tool(ui, Icon::Pen, "Edit").clicked() {
                    take = Some(i);
                }
                if running && a.can_steer() && tool(ui, Icon::Send, "Tell Cue now").clicked() {
                    now = Some(i);
                }
                let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(words).size(12.5).color(FG)).truncate())
                        .on_hover_text(text);
                });
            });
        });
        if !focus.label.is_empty() {
            ui.add(
                Label::new(
                    RichText::new(&focus.label)
                        .size(11.)
                        .color(ACCENT.lerp_to_gamma(DIM, 0.45)),
                )
                .truncate(),
            )
            .on_hover_text(format!("Selected when queued · {}", focus.label));
        }
    }
    if a.followups.len() > 3 {
        label(ui, &format!("{} more", a.followups.len() - 3));
    }
    if let Some(i) = remove {
        a.followups.remove(i);
    } else if let Some(i) = take {
        // What is being typed takes the message's place in line with the current selection.
        let (text, _) = a.followups.remove(i);
        let typed = std::mem::replace(&mut a.prompt, text);
        if !typed.trim().is_empty() {
            a.followups.insert(i, (typed, selection.snapshot()));
        }
    } else if let Some(i) = now {
        let (text, selection) = a.followups.remove(i);
        let typed = std::mem::replace(&mut a.prompt, text);
        a.steer(selection);
        a.prompt = typed;
    }
}
