//! Short, factual progress from the provider. Never render protocol payloads or private reasoning.
use super::*;
use crate::providers::Activity;

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

pub(super) fn freshness(activity: Activity) -> String {
    if activity.events == 0 && activity.idle.as_secs() < 60 {
        return "Waiting for first update".into();
    }
    match activity.idle.as_secs() {
        0..=2 => "Updated just now".into(),
        n @ 3..=59 => format!("Updated {n}s ago"),
        _ => format!("Quiet for {}", clock(activity.idle)),
    }
}

fn demo() -> Activity {
    Activity {
        stage: "Listening to bars 5–8",
        idle: Duration::from_secs(1),
        output_chars: 684,
        events: 17,
        recent: {
            let mut samples = [0; 30];
            samples[21..].copy_from_slice(&[3, 2, 1, 0, 0, 1, 2, 5, 3]);
            samples
        },
    }
}

pub(super) fn status(a: &Producer) -> Option<Activity> {
    a.job
        .as_ref()
        .map(Job::activity)
        .or_else(|| a.demo_reply.then(demo))
}

pub(super) fn show(ui: &mut Ui, a: &mut Producer) {
    let Some(now) = status(a) else { return };
    let (steps, message) = if let Some(job) = &a.job {
        let text = job.progress();
        let message = if text.strip_suffix('…') == Some(now.stage) {
            String::new()
        } else {
            text
        };
        (job.milestones(), message)
    } else {
        // The screenshot fixture has no live provider or user data.
        let steps = [
            ("Checking sign-in", 0),
            ("Opening session", 1),
            ("Sending request", 2),
            ("Waiting for a reply", 2),
            ("Receiving reply", 9),
            ("Receiving edits", 13),
        ];
        (
            steps
                .map(|(stage, seconds)| (stage, Duration::from_secs(seconds)))
                .to_vec(),
            "Just guitar and bass for four bars. The drums enter on bar five, behind the beat."
                .into(),
        )
    };
    if a.sending {
        conversations::assistant_message(ui, a.mode, &a.current_origin, &message, None);
    }
    let rows = a
        .job
        .as_ref()
        .map_or_else(work::demo, |job| job.rows(false));
    if !rows.is_empty() {
        work::show(ui, &rows, &mut a.commands, None, a.prefs.studio.show_work);
        return;
    }
    let elapsed = a.started.filter(|_| a.sending).map(|t| t.elapsed());
    timeline(ui, now, &steps, elapsed);
}

/// This is a traffic indicator. It never advances a progress estimate or
/// schedules extra frames. The existing provider poll drives the brief flash.
pub(super) fn signal(ui: &Ui, dot: Pos2, radius: f32, live: Activity) {
    let p = ui.painter();
    let quiet = live.idle.as_secs() >= 60;
    let ink = if quiet {
        AMBER
    } else if live.events == 0 {
        DIM
    } else {
        MINT
    };
    if live.events != 0 && live.idle.as_millis() < 850 && ui.style().animation_time > 0. {
        let fade = 1. - live.idle.as_secs_f32() / 0.85;
        p.circle_filled(dot, radius + 4. * fade, ink.gamma_multiply(0.32 * fade));
    }
    p.circle_filled(dot, radius, ink);
}

fn meter(p: &Painter, r: Rect, now: Activity) {
    let step = r.width() / now.recent.len() as f32;
    for (i, &n) in now.recent.iter().enumerate() {
        let center = pos2(r.left() + step * (i as f32 + 0.5), r.center().y);
        let (height, color) = if n == 0 {
            (2., BORDER)
        } else {
            (6. + n.ilog2() as f32 * 1.5, MINT)
        };
        p.rect_filled(Rect::from_center_size(center, vec2(2., height)), 1., color);
    }
}

fn timeline(ui: &mut Ui, now: Activity, steps: &[(&str, Duration)], elapsed: Option<Duration>) {
    let id = ui.make_persistent_id("activity expanded");
    let expanded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let quiet = now.idle >= Duration::from_secs(60);
    ui.add_space(4.);
    let toggle = steps.len() > 4;
    let (r, hit) = ui.allocate_exact_size(
        vec2(ui.available_width(), 24.),
        if toggle {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    let summary = if now.output_chars > 0 {
        format!("{} characters", now.output_chars)
    } else {
        match now.events {
            0 => "Activity".into(),
            1 => "1 update".into(),
            n => format!("{n} updates"),
        }
    };
    let color = if toggle && hit.hovered() { FG } else { DIM };
    let g = p.layout_no_wrap(summary, bold(12.), color);
    let start = r.left() + g.size().x + 12.;
    p.galley(ink_origin(&g, r.left_center(), Align::Min), g, color);
    let end = r.right() - if toggle { 30. } else { 0. };
    if now.events > 0 && end - start >= 75. {
        meter(p, r.with_min_x(start.max(end - 105.)).with_max_x(end), now);
    }
    let hit = hit.on_hover_text(format!("{} updates from the provider. Each bar shows two seconds of activity, newest on the right.", now.events));
    if toggle {
        icon(
            p,
            r.right_center() - vec2(10., 0.),
            if expanded {
                Icon::Expand
            } else {
                Icon::Collapse
            },
            color,
        );
        let hint = if expanded {
            "Show recent activity"
        } else {
            "Show earlier activity"
        };
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
        if hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(hint)
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(id, !expanded));
        }
    }

    let start = if expanded {
        0
    } else {
        steps.len().saturating_sub(4)
    };
    let rows = &steps[start..];
    let (r, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), rows.len() as f32 * 23.),
        Sense::hover(),
    );
    let p = ui.painter();
    if rows.len() > 1 {
        p.vline(
            r.left() + 5.,
            r.top() + 11.5..=r.bottom() - 11.5,
            Stroke::new(1.0_f32, BORDER),
        );
    }
    for (i, &(stage, at)) in rows.iter().enumerate() {
        let active = i + 1 == rows.len();
        let dot = r.min + vec2(5., 11.5 + 23. * i as f32);
        let color = if active { FG } else { DIM };
        if active {
            signal(ui, dot, 3.5, now);
        } else {
            p.circle_filled(dot, 2.5, BORDER);
        }
        let stamp = if active && let Some(total) = elapsed {
            p.layout_no_wrap(
                clock(total),
                FontId::monospace(11.),
                if quiet { AMBER } else { MINT },
            )
        } else {
            p.layout_no_wrap(clock(at), FontId::monospace(11.), DIM)
        };
        let end = pos2(r.right(), dot.y);
        let mut job =
            text::LayoutJob::simple_singleline(stage.into(), FontId::proportional(13.), color);
        job.wrap = text::TextWrapping::truncate_at_width(r.width() - stamp.size().x - 26.);
        let g = p.layout_job(job);
        p.galley(ink_origin(&g, dot + vec2(12., 0.), Align::Min), g, color);
        p.galley(ink_origin(&stamp, end, Align::Max), stamp, DIM);
    }
    if quiet {
        ui.add(
            Label::new(
                RichText::new(
                    "No new updates yet. You can keep waiting, or stop and recover your prompt.",
                )
                .color(DIM)
                .size(12.),
            )
            .wrap(),
        );
    }
}
