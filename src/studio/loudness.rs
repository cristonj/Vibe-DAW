//! The song's volume where it can always be reached: in the top bar, or in the
//! footer when the window is too narrow. It is the mixer's Master fader.

use super::*;
use crate::skin::{control_menu, slider_thumb, travel};

/// The speaker and its slider.
pub(super) const WIDTH: f32 = 138.;

fn speaker(p: &Painter, at: Pos2, volume: f32, ink: Color32) {
    let at = at - vec2(3., 0.);
    let cone = [
        (-6., -2.5),
        (-3., -2.5),
        (1., -6.),
        (1., 6.),
        (-3., 2.5),
        (-6., 2.5),
    ];
    let cone = cone.map(|(x, y)| at + vec2(x, y));
    let stroke = Stroke::new(1.5_f32, ink);
    p.add(Shape::closed_line(cone.to_vec(), stroke));
    for (radius, from) in [(4., 0.01), (8., 0.6)] {
        if volume >= from {
            let arc = (-4..=4).map(|i| {
                let angle = i as f32 * 0.2;
                at + vec2(1., 0.) + radius * vec2(angle.cos(), angle.sin())
            });
            p.add(Shape::line(arc.collect(), stroke));
        }
    }
}

impl Studio {
    pub(super) fn master_volume(&mut self, ui: &mut Ui, r: Rect) {
        const VOLUME: AutomationTarget = AutomationTarget::Volume;
        let live = self.live();
        let on = (None, VOLUME);
        let lane = self.project.master_automation.read(VOLUME, live.beat);
        let rail = r.with_min_x(r.left() + 30.).with_max_x(r.right() - 8.);
        let hit = ui
            .interact(
                rail.expand2(vec2(7., 0.)),
                ui.id().with("master volume"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let zero = VOLUME.normalize(0.);
        let ask = live.run(on, &mut self.project.master_db, lane, |v, auto, link| {
            let mut x = auto.unwrap_or(*v);
            let locked = auto.is_some();
            let ask = control_menu(&hit, &mut x, -60.0..=12., 0., Some(locked), link);
            if locked {
                return ask.or(hit.clicked().then_some(Ask::Automation));
            }
            let at = VOLUME.normalize(x).clamp(0., 1.);
            let next = travel(&hit, at, rail.left(), rail.width(), false, zero);
            if next != at {
                *v = VOLUME.value(next);
            } else if x != *v {
                *v = x;
            }
            ask
        });
        let db = live.shown(on, self.project.master_db, lane);
        let at = VOLUME.normalize(db).clamp(0., 1.);
        let active = hit.hovered() || hit.dragged() || hit.has_focus();
        let p = ui.painter();
        let ink = if active { FG } else { DIM };
        speaker(p, pos2(r.left() + 13., r.center().y), at, ink);
        slider_thumb(p, rail, at, ACCENT, active, false);
        hit.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(db), "Master volume"));
        let now = if db <= -60. {
            "Off".into()
        } else {
            format!("{db:.1} dB")
        };
        let tip = if lane.is_some() {
            format!("Master volume {now} · Automated · Click to edit its lane")
        } else {
            format!(
                "Master volume {now} · Changes the song and its exports · Double-click for 0 dB"
            )
        };
        if hit.dragged() {
            hit.show_tooltip_text(tip);
        } else {
            hit.on_hover_text(tip);
        }
        if let Some(ask) = ask {
            self.asked(None, VOLUME, ask);
        }
    }
}
