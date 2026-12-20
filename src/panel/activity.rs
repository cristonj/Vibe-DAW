//! Short, factual progress from the provider. Never render protocol payloads or private reasoning.
use super::*;
use crate::providers::Activity;

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

pub(super) fn freshness(idle: Duration) -> String {
    match idle.as_secs() {
        0..=2 => "Updated just now".into(),
        n @ 3..=59 => format!("Updated {n}s ago"),
        _ => format!("Quiet for {}", clock(idle)),
    }
}

fn demo() -> Activity {
    Activity {
        stage: "Receiving edits",
        idle: Duration::from_secs(1),
        output_chars: 684,
        events: 17,
    }
}

pub(super) fn status(a: &Producer) -> Option<Activity> {
    a.job
        .as_ref()
        .map(Job::activity)
        .or_else(|| a.demo_reply.then(demo))
}

pub(super) fn show(ui: &mut Ui, a: &Producer) {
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
        (steps.map(|(stage, seconds)| (stage, Duration::from_secs(seconds))).to_vec(),
            "I’m leaving the first four bars sparse, with a muted guitar and a low bass pulse. The drums come in on bar five, just behind the beat.".into())
    };
    if a.sending {
        conversations::assistant_message(ui, a.mode, &a.current_origin, &message);
    }
    timeline(ui, now, &steps);
}

fn timeline(ui: &mut Ui, now: Activity, steps: &[(&str, Duration)]) {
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
        format!("{} characters received", now.output_chars)
    } else {
        match now.events {
            0 => "Activity".into(),
            1 => "1 provider update".into(),
            n => format!("{n} provider updates"),
        }
    };
    let color = if toggle && hit.hovered() { FG } else { DIM };
    anchored_text(p, r.left_center(), Align::Min, &summary, bold(12.), color);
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
        let mark = if active {
            if quiet { AMBER } else { MINT }
        } else {
            BORDER
        };
        p.circle_filled(dot, if active { 3.5 } else { 2.5 }, mark);
        let stamp = p.layout_no_wrap(clock(at), FontId::monospace(11.), DIM);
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
