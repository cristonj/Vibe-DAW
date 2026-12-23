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
    let mut rows = a
        .job
        .as_ref()
        .map_or_else(work::demo, |job| job.rows(false));
    if a.sending {
        rows.retain(|r| !r.text || r.label.trim() != message.trim());
    }
    if let Some(job) = &a.job {
        let board = job.board().clone();
        cards::plan(ui, &board.steps());
        if let Some(q) = board.question()
            && let Some(answer) = cards::question(ui, &q, &a.prompt)
        {
            board.answer(&answer);
        }
    }
    let elapsed = a.started.filter(|_| a.sending).map(|t| t.elapsed());
    ui.push_id((a.chat_id, a.started), |ui| {
        work::show(
            ui,
            &rows,
            &mut a.commands,
            Some(now.stage),
            a.prefs.studio.expand_work,
            |ui| timeline(ui, now, &steps, elapsed),
        );
    });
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
    let quiet = now.idle >= Duration::from_secs(60);
    ui.horizontal(|ui| {
        ui.small(freshness(now)).on_hover_text(format!(
            "{} updates · {} characters",
            now.events, now.output_chars
        ));
        if ui.available_width() > 80. {
            let (r, _) = ui.allocate_exact_size(vec2(80., 16.), Sense::hover());
            meter(ui.painter(), r, now);
        }
    });
    let rows = steps;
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
