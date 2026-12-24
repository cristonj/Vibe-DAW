//! The song's volume where it can always be reached: in the top bar, or in the
//! footer when the window is too narrow. It is the mixer's Master fader.

use super::*;
use crate::skin::{control_menu, nudge, quiet_face, slider_thumb, stepped_key, travel};

/// The speaker, its slider and the volume in numbers.
pub(super) const WIDTH: f32 = 194.;
const READING: f32 = 58.;
/// How many volumes can be kept.
pub(crate) const FAVORITES: usize = 8;
const PRESETS: [f32; 5] = [0., -3., -6., -12., -18.];

/// What the speaker key does. Only the speakers know, never the song.
#[derive(Default)]
pub(crate) struct Speakers {
    pub muted: bool,
}

fn decibels(db: f32) -> String {
    if db <= -60. {
        "Off".into()
    } else {
        units::db(db)
    }
}

fn speaker(p: &Painter, at: Pos2, volume: f32, ink: Color32, muted: bool) {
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
    let stroke = Stroke::new(2_f32, ink);
    p.add(Shape::closed_line(cone.to_vec(), stroke));
    if muted {
        let x = at + vec2(7.5, 0.);
        for side in [-3., 3.] {
            p.line_segment([x - vec2(3., side), x + vec2(3., side)], stroke);
        }
        return;
    }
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
        let key = r.with_max_x(r.left() + 26.);
        let reading = r.with_min_x(r.right() - READING);
        let rail = r
            .with_min_x(key.right() + 8.)
            .with_max_x(reading.left() - 8.);
        let hit = ui
            .interact(
                rail.expand2(vec2(7., 0.)),
                ui.id().with("master volume"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let zero = VOLUME.normalize(0.);
        let mut ask = live.run(on, &mut self.project.master_db, lane, |v, auto, link| {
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
        let muted = self.speakers.muted;
        slider_thumb(p, rail, at, if muted { DIM } else { ACCENT }, active, false);
        hit.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(db), "Master volume"));
        self.speaker_key(ui, key, at);
        self.volume_reading(ui, reading, lane, &mut ask);
        let now = decibels(db);
        let tip = if lane.is_some() {
            format!("Master volume {now} · Automated · Click to edit its lane")
        } else {
            format!(
                "Master volume {now} · Changes the song and its exports\nHold Shift for small steps · Double-click for 0 dB"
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

    /// Turns the speakers off and on without changing the song.
    fn speaker_key(&mut self, ui: &mut Ui, key: Rect, volume: f32) {
        let muted = self.speakers.muted;
        let hit = ui
            .interact(key, ui.id().with("speakers"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let face = key
            .with_min_y(key.center().y - 13.)
            .with_max_y(key.center().y + 13.);
        let face = quiet_face(ui.painter(), face.intersect(key), &hit, false);
        let ink = if muted {
            AMBER
        } else if hit.hovered() || hit.has_focus() {
            FG
        } else {
            DIM
        };
        speaker(ui.painter(), face.center(), volume, ink, muted);
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), muted, "Mute speakers")
        });
        let tip = if muted {
            "Muted · Click to hear Vibe again"
        } else {
            "Mute · Only what you hear, not the song or its exports"
        };
        if hit.on_hover_text(tip).clicked() {
            self.speakers.muted = !muted;
            audio::mute(!muted);
        }
    }

    /// The volume in numbers. It opens exact steps, presets and favorites.
    fn volume_reading(&mut self, ui: &mut Ui, r: Rect, lane: Option<f32>, ask: &mut Option<Ask>) {
        let live = self.live();
        let on = (None, AutomationTarget::Volume);
        let db = live.shown(on, self.project.master_db, lane);
        let hit = ui
            .interact(r, ui.id().with("volume reading"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let face = r
            .with_min_y(r.center().y - 13.)
            .with_max_y(r.center().y + 13.);
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&hit));
        let face = quiet_face(ui.painter(), face.intersect(r), &hit, open);
        let ink = if open || hit.hovered() || hit.has_focus() {
            FG
        } else {
            DIM
        };
        let now = decibels(db);
        text(
            ui.painter(),
            face.center(),
            Align2::CENTER_CENTER,
            &now,
            12.,
            ink,
        );
        hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Speakers and metering · {now}"),
            )
        });
        if self.capture_target("volume") {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&hit));
            self.speakers.muted = true;
        }
        let mut prefs = self.producer.studio_prefs();
        Popup::menu(&hit)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(300.);
                ui.spacing_mut().item_spacing = vec2(4., 6.);
                let locked = live.run(on, &mut self.project.master_db, lane, |v, auto, _| {
                    let mut shown = auto.unwrap_or(*v);
                    ui.add_enabled_ui(auto.is_none(), |ui| {
                        volume_options(ui, &mut shown, &mut prefs.volumes)
                    });
                    if auto.is_none() && shown != *v {
                        *v = shown;
                    }
                    auto.is_some()
                });
                ui.add_space(2.);
                if locked {
                    crate::skin::label(ui, "The song's volume lane sets this.");
                    if ui.ink_button("Edit automation").clicked() {
                        *ask = Some(Ask::Automation);
                        ui.close();
                    }
                } else {
                    crate::skin::label(ui, "Changes the song and its exports.");
                }
            });
        self.producer.set_studio_prefs(prefs.sanitized());
        if !open {
            hit.on_hover_text("Exact volume, presets and favorites");
        }
    }
}

/// An exact number, then volumes to jump to.
fn volume_options(ui: &mut Ui, db: &mut f32, kept: &mut Vec<f32>) {
    ui.horizontal(|ui| {
        ui.label("Master volume");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Favorites are kept as they read, to a tenth.
            let now = (*db * 10.).round() / 10.;
            let place = kept.iter().position(|v| (v - now).abs() < 0.05);
            let (r, star) = ui.allocate_exact_size(vec2(26., 28.), Sense::click());
            let full = place.is_none() && kept.len() >= FAVORITES;
            let name = match (place.is_some(), full) {
                (true, _) => "Remove from favorites",
                (_, true) => "Remove a favorite first",
                _ => "Add to favorites",
            };
            let ink = if place.is_some() {
                AMBER
            } else if star.hovered() || star.has_focus() {
                FG
            } else {
                DIM
            };
            icon(ui.painter(), r.center(), Icon::Bookmark, ink);
            star.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
            let star = star
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(name);
            if star.clicked() {
                match place {
                    Some(i) => {
                        kept.remove(i);
                    }
                    None if !full => kept.push(now),
                    None => {}
                }
            }
            ui.spacing_mut().interact_size = vec2(96., 28.);
            let number = ui
                .add(stepped_key(
                    DragValue::new(db)
                        .range(-60.0..=12.)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                ))
                .on_hover_text("Drag, type or use the arrows · Hold Shift to drag in small steps");
            if !number.has_focus() {
                nudge(ui, &number, db, -60., 12., 0.5);
            }
        });
    });
    // An empty row is as tall as a full one, so the bookmark never moves.
    let mut row = |ui: &mut Ui, name: &str, volumes: &[f32]| {
        crate::skin::label(ui, name);
        if volumes.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
            let hint = "Use the bookmark to keep this volume";
            text(
                ui.painter(),
                r.left_center(),
                Align2::LEFT_CENTER,
                hint,
                12.,
                DIM,
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 7.;
            for &v in volumes {
                if tab(ui, &units::minus(format!("{v} dB")), (*db - v).abs() < 0.05).clicked() {
                    *db = v;
                }
            }
        });
    };
    row(ui, "Presets", &PRESETS);
    row(ui, "Favorites", kept);
}
