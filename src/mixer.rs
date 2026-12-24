//! Draw channel strips and edit track routing, levels, and effects.

use crate::editor::{
    arrangement::commands::{landing as reordered, reorder},
    context,
    selection::{Mix, edge_pull},
};
use crate::{model::AutomationTarget as Target, skin::*, studio::*, units};
use controllers::Live;
use eframe::egui::*;

mod compare;
mod effects;
/// Space between the tray's edge and what it holds.
pub(crate) const TRAY: Vec2 = vec2(12., 8.);
/// A track, or the master, its control and what to do with it.
type Asked = (Option<usize>, Target, Ask);
mod graph;
mod meters;
mod panel;
mod strip_menu;
pub(crate) use effects::{PRESETS, preset};
pub(crate) use meters::{Meters, Reading, decibels};
pub(crate) use panel::{Loudness, Panel};
/// A small lane curve beside a value that follows automation.
fn automated_mark(p: &Painter, at: Pos2) {
    let points = [
        vec2(-4., 2.5),
        vec2(-1., 2.5),
        vec2(2., -2.5),
        vec2(4., -2.5),
    ];
    let points = points.map(|v| at + v).to_vec();
    p.add(Shape::line(points, Stroke::new(1.5_f32, MINT)));
}
/// A control's value, with the mark at its left while automation moves it.
fn value_text(p: &Painter, at: Pos2, text: &str, ink: Color32, automated: bool) {
    centered_text(p, at, text, bold(12.), ink);
    if automated {
        let half = p.layout_no_wrap(text.into(), bold(12.), ink).size().x * 0.5;
        automated_mark(p, at - vec2(half + 8., 0.));
    }
}
fn toggle(
    ui: &mut Ui,
    id: Id,
    at: Pos2,
    width: f32,
    caption: &str,
    active: &mut bool,
    accent: Color32,
) {
    let r = Rect::from_center_size(at, vec2(width, 21.));
    if latch(ui, id, r, caption, *active, accent).clicked() {
        *active = !*active;
    }
}
// While a lane is enabled the mixer follows the playhead. Open the owning
// lane on click rather than letting a drag change an inaudible base value.
fn mixer_hit(ui: &Ui, r: Rect, id: Id, automated: bool, cursor: CursorIcon) -> Response {
    if automated {
        ui.interact(r, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Automated · Click to edit this lane")
    } else {
        ui.interact(r, id, Sense::click_and_drag())
            .on_hover_cursor(cursor)
    }
}
/// The controller linked to a control. The outer None means it takes none.
type Link = Option<Option<u8>>;
fn pan(
    ui: &mut Ui,
    id: Id,
    r: Rect,
    value: &mut f32,
    col: Color32,
    auto: Option<f32>,
    link: Link,
) -> Option<Ask> {
    let hit = mixer_hit(
        ui,
        r.expand2(vec2(6., 0.)),
        id,
        auto.is_some(),
        CursorIcon::ResizeHorizontal,
    );
    let automated = auto.is_some();
    let mut displayed = auto.unwrap_or(*value);
    let ask = control_menu(&hit, &mut displayed, -1.0..=1., 0., Some(automated), link);
    if !automated {
        *value = displayed;
    }
    let hit = hit.named("Pan");
    let t = (auto.unwrap_or(*value) + 1.) * 0.5;
    let v = if automated {
        t
    } else {
        travel(&hit, t, r.left(), r.width(), false, 0.5)
    };
    if v != t {
        *value = v * 2. - 1.;
    }
    let p = ui.painter();
    let x = r.center().x;
    line(p, pos2(x, r.top()), pos2(x, r.bottom()), DIM);
    slider_thumb(p, r, v, col, hit.hovered() || hit.dragged(), true);
    if r.width() > 66. {
        for (pos, label) in [
            (r.left_center() - vec2(12., 0.), "L"),
            (r.right_center() + vec2(12., 0.), "R"),
        ] {
            if automated && label == "L" {
                continue;
            }
            centered_text(p, pos, label, FontId::proportional(10.), DIM);
        }
    }
    if automated {
        automated_mark(p, r.left_center() - vec2(10., 0.));
        return ask.or(hit.clicked().then_some(Ask::Automation));
    }
    hit.on_hover_text(format!(
        "Pan {} · double-click to center · Shift for precision",
        units::signed(*value * 100., 0)
    ));
    ask
}
/// The marks beside a fader, equally far apart. Steps are small around unity,
/// where a mix is made, and wider toward silence.
const MARKS: [f32; 10] = [12., 6., 0., -6., -12., -18., -24., -36., -48., -60.];
const GAPS: f32 = (MARKS.len() - 1) as f32;
/// How far down the slot a level sits, from 0 at the top to 1.
fn fader_place(db: f32) -> f32 {
    let i = MARKS.partition_point(|m| *m > db).clamp(1, MARKS.len() - 1);
    let (above, below) = (MARKS[i - 1], MARKS[i]);
    ((i - 1) as f32 + (above - db) / (above - below)).clamp(0., GAPS) / GAPS
}
fn fader_level(place: f32) -> f32 {
    let at = place.clamp(0., 1.) * GAPS;
    let i = (at as usize).min(MARKS.len() - 2);
    MARKS[i] + (MARKS[i + 1] - MARKS[i]) * (at - i as f32)
}
/// Every how many marks a number fits, counted from 0 dB.
fn numbered(gap: f32) -> usize {
    if gap * 2. >= 11. { 2 } else { 4 }
}
#[allow(clippy::too_many_arguments)]
fn fader(
    ui: &mut Ui,
    id: Id,
    r: Rect,
    base: &mut f32,
    reading: Reading,
    col: Color32,
    auto: Option<f32>,
    link: Link,
) -> Option<Ask> {
    let automated = auto.is_some();
    let mut lane = auto.unwrap_or(*base);
    let db = if automated { &mut lane } else { base };
    let p = ui.painter();
    // Whole pixels between marks, or rounding would make the gaps differ.
    let dot = ui.ctx().pixels_per_point();
    let gap = (r.height() * dot / GAPS).floor().max(1.) / dot;
    let top = ((r.center().y - gap * GAPS / 2.) * dot).round() / dot;
    let r = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), gap * GAPS));
    // Center the numbers, slot and meter as one group.
    let wide = r.width() > 108.;
    let x = r.center().x + if wide { -6. } else { 3. };
    let target = Rect::from_min_max(
        pos2(x - 20., r.top() - 10.),
        pos2(x + 20., r.bottom() + 10.),
    );
    let resp = mixer_hit(ui, target, id, automated, CursorIcon::ResizeVertical).named("Volume");
    let old = fader_place(*db);
    let t = if automated {
        old
    } else {
        travel(&resp, old, r.top(), r.height(), true, fader_place(0.))
    };
    if t != old {
        *db = if t == fader_place(0.) {
            0.
        } else {
            fader_level(t)
        };
    }
    let pos = |db: f32| r.top() + r.height() * fader_place(db);
    let y = pos(*db);
    let active = resp.hovered() || resp.dragged();
    let ask = control_menu(&resp, db, -60.0..=12., 0., Some(automated), link)
        .or((automated && resp.clicked()).then_some(Ask::Automation));
    if !automated {
        resp.on_hover_text(format!(
            "{} · Shift for precision · double-click for unity",
            units::db(*db)
        ));
    }
    let every = numbered(gap);
    for (i, tick) in MARKS.into_iter().enumerate() {
        let a = r.top() + gap * i as f32 + 0.5 / dot;
        line(
            p,
            pos2(x - 19., a),
            pos2(x - 13., a),
            if tick == 0. { FG } else { DIM },
        );
        if i % every == 2 % every {
            anchored_text(
                p,
                pos2(x - 21., a),
                Align::Max,
                &units::minus(tick.to_string()),
                FontId::proportional(9.),
                DIM,
            );
        }
    }
    let slot = Rect::from_min_max(pos2(x - 3., r.top() - 3.), pos2(x + 3., r.bottom() + 3.));
    p.rect_filled(slot.translate(vec2(0., 1.)).expand(0.5), 1., BORDER);
    p.rect_filled(slot, 1., Color32::from_gray(1));
    led(
        p,
        Rect::from_min_max(pos2(x - 1., y), pos2(x + 1., r.bottom())),
        col,
    );
    let meter = Rect::from_min_max(pos2(x + 21., r.top()), pos2(x + 32., r.bottom()));
    meters::stereo(p, meter, &reading);
    fader_cap(p, pos2(x, y), active, col);
    ask
}
#[allow(clippy::too_many_arguments)]
fn knob(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    label: &str,
    value: &mut f32,
    col: Color32,
    mut auto: Option<f32>,
    link: Link,
) -> Option<Ask> {
    let automated = auto.is_some();
    let value = auto.as_mut().unwrap_or(value);
    let filter = label == "Low pass";
    let mut norm = if filter {
        (*value / 40.).ln() / 500f32.ln()
    } else {
        *value
    };
    let previous_norm = norm;
    let mut hit = mixer_hit(ui, r, id, automated, CursorIcon::ResizeVertical).named(label);
    if !automated {
        hit = hit.on_hover_text("Drag vertically · Shift for precision · double-click to reset");
    }
    let radius = (r.height() * 0.5 - 21.5).clamp(13., 30.);
    if automated {
        // The lane decides.
    } else if hit.double_clicked() {
        *value = if filter { 18000. } else { 0. };
        norm = if filter {
            450f32.ln() / 500f32.ln()
        } else {
            0.
        };
    } else {
        let step = if hit.has_focus() {
            ui.input(|i| i.key_pressed(Key::ArrowUp) as i8 - i.key_pressed(Key::ArrowDown) as i8)
        } else {
            0
        };
        let scale = if ui.input(|i| i.modifiers.shift) {
            840.
        } else {
            140.
        };
        if hit.dragged_by(PointerButton::Primary) || step != 0 {
            norm = (norm + (hit.drag_delta().x - hit.drag_delta().y + step as f32 * 1.4) / scale)
                .clamp(0., 1.);
            *value = if filter {
                (40. * 500f32.powf(norm)).min(20000.)
            } else {
                norm
            };
        }
    }
    crate::studio::dial_sound(&hit, previous_norm, norm);
    let p = ui.painter();
    let c = r.center();
    rotary(p, c, radius, norm, col, hit.hovered() || hit.dragged());
    centered_text(
        p,
        c - vec2(0., radius + 12.),
        label,
        FontId::proportional(12.),
        DIM,
    );
    let v = if filter {
        if *value > 1000. {
            format!("{:.1} kHz", *value / 1000.)
        } else {
            format!("{:.0} Hz", *value)
        }
    } else {
        units::percent(*value)
    };
    value_text(p, c + vec2(0., radius + 10.), &v, FG, automated);
    control_menu(
        &hit,
        value,
        if filter { 40.0..=20000. } else { 0.0..=1. },
        if filter { 18000. } else { 0. },
        Some(automated),
        link,
    )
    .or((automated && hit.clicked()).then_some(Ask::Automation))
}
impl Studio {
    fn mixer_effects(&mut self, ui: &mut Ui, fx_width: f32, h: f32, live: &Live) -> Option<Asked> {
        let mut edit = None;
        let (fx, _) = ui.allocate_exact_size(vec2(fx_width, h), Sense::hover());
        let p = ui.painter();
        raised(p, fx, 7.into(), PANEL.lerp_to_gamma(RAISED, 0.45), false);
        heading_icon(p, fx.min + vec2(21., 18.), Icon::Sliders, FG);
        let t = &mut self.project.tracks[self.track];
        let _owner = owner(&t.name);
        let key = Rect::from_center_size(fx.right_top() + vec2(-37., 17.), vec2(58., 24.));
        let hit = ui.interact(key, ui.id().with("vst-rack"), Sense::click());
        let failure = t
            .inserts
            .iter()
            .any(|s| !s.bypass && (s.failed() || crate::plugins::lookup(&s.uid).is_none()));
        let on = !t.inserts.is_empty();
        let face = key_face(p, key, &hit, RAISED, on);
        let caption = if failure {
            "VST 3 !".into()
        } else if on {
            format!("VST 3 · {}", t.inserts.len())
        } else {
            "VST 3".into()
        };
        let ink = if failure {
            AMBER
        } else if on {
            MINT
        } else {
            FG
        };
        let shift = if on { 0. } else { 9. };
        centered_text(
            p,
            face.center() + vec2(shift, 0.),
            &caption,
            bold(11.5),
            ink,
        );
        if !on {
            icon(p, face.center() - vec2(18., 0.), Icon::Plus, ink);
        }
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, called("VST 3 plug-ins")));
        if hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Manage VST 3 instruments and effects")
            .clicked()
        {
            self.inserts.open(t);
        }
        for (y, name, font, ink) in [
            (11., "Effects", bold(12.5), FG),
            (25., t.name.as_str(), FontId::proportional(11.5), DIM),
        ] {
            let mut line = text::LayoutJob::simple_singleline(name.into(), font, ink);
            line.wrap = text::TextWrapping::truncate_at_width(fx.width() - 110.);
            let g = p.layout_job(line);
            p.galley(ink_origin(&g, fx.min + vec2(39., y), Align::Min), g, ink);
        }
        line(
            p,
            fx.left_top() + vec2(10., 35.),
            fx.right_top() + vec2(-10., 35.),
            RAISED,
        );
        let size = vec2(fx.width() / 2., (h - 36.) / 2.);
        for (n, (name, val, target)) in [
            ("Low pass", &mut t.cutoff, Target::Cutoff),
            ("Drive", &mut t.drive, Target::Drive),
            ("Echo", &mut t.delay, Target::Delay),
            ("Space", &mut t.space, Target::Space),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                fx.min + vec2((n % 2) as f32 * size.x, 36. + (n / 2) as f32 * size.y),
                size,
            );

            let lane = t.automation.read(target, live.beat);
            let ask = live.run((Some(t.id.0), target), val, lane, |v, auto, link| {
                knob(ui, r, ui.id().with(("fx", n)), name, v, ACCENT, auto, link)
            });
            if let Some(ask) = ask {
                edit = Some((Some(self.track), target, ask));
            }
        }
        edit
    }

    /// The new order's position for track `i` when it is dropped at `x`.
    fn strip_slot(&self, i: usize, x: f32, area: Rect, width: f32) -> usize {
        let ids = context::track_ids(self, i);
        let slot = ((x - area.left()) / width).round().max(0.) as usize;
        let before = (0..slot.min(self.project.tracks.len()))
            .filter(|k| !ids.contains(k))
            .count();
        before + ids.iter().position(|&k| k == i).unwrap_or(0)
    }

    pub fn mixer(&mut self, ui: &mut Ui) {
        const FADE: f32 = 46.;
        let console = ui.max_rect().expand2(TRAY);
        let available = ui.available_size();
        let count = self.project.tracks.len();
        if count == 0 {
            ui.centered_and_justified(|ui| label(ui, "Add a track to start mixing."));
            return;
        }
        let fx_width = (available.x * 0.24).clamp(171., 250.);
        let gap = ui.spacing().item_spacing.x;
        let room = available.x - fx_width - gap;
        let width = ((room - gap) / (count + 1) as f32).clamp(84., 158.);
        // The master keeps its place at the right while the tracks scroll.
        let view = room - width - gap;
        let bar = if width * count as f32 > view { 11. } else { 0. };
        let h = available.y - 3.;
        let tall = (h - bar).max(170.);
        let live = self.live();
        let mut edit = None;
        let mut moving = None;
        let strip_at = |min: Pos2| Rect::from_min_size(min + vec2(3., 0.), vec2(width - 6., tall));
        ui.horizontal_top(|ui| {
            edit = self.mixer_effects(ui, fx_width, tall, &live);
            let mut scroll = ScrollArea::horizontal()
                .id_salt("channels")
                .max_width(view)
                .show(ui, |ui| {
                    let size = vec2(width * count as f32, tall);
                    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                    let strips = self.project.tracks.iter().map(|t| t.id.0);
                    if let Some(i) = self.guide.strip_wanted(strips) {
                        let r = strip_at(area.min + vec2(width * i as f32, 0.));
                        ui.scroll_to_rect(r, None);
                    }
                    for i in 0..count {
                        let r = strip_at(area.min + vec2(width * i as f32, 0.));
                        if ui.is_rect_visible(r) {
                            let (ask, held) = self.channel_strip(ui, r, i, &live);
                            edit = ask.or(edit.take());
                            moving = held.map(|(pos, drop)| (i, pos, drop)).or(moving);
                        }
                    }
                    if let Some((i, pos, false)) = moving {
                        let to = self.strip_slot(i, pos.x, area, width);
                        let (order, at) = reordered(self, i, to);
                        let moved = context::track_ids(self, i).len();
                        let slot = order.get(at + moved).copied().unwrap_or(count);
                        let x = area.left() + width * slot as f32;
                        ui.painter().vline(
                            x.clamp(area.left() + 1., area.right() - 1.),
                            area.y_range(),
                            Stroke::new(2_f32, MINT),
                        );
                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    }
                    area
                });
            let area = scroll.inner;
            let seen = scroll.inner_rect;
            // Scrolled strips draw slightly past the view and their shadows hang
            // below it, so the fades reach as far.
            let drawn = seen
                .expand(ui.visuals().clip_rect_margin)
                .with_max_y(ui.clip_rect().bottom().min(console.bottom() - 2.));
            let far = (scroll.content_size.x - seen.width()).max(0.);
            let offset = scroll.state.offset.x;
            for (side, hidden) in [(Align::Min, offset), (Align::Max, far - offset)] {
                // Strips sink into the tray where more of them wait past the edge.
                let band = if side == Align::Min {
                    drawn.with_max_x(seen.left() + FADE)
                } else {
                    drawn.with_min_x(seen.right() - FADE)
                };
                console_side_fade(ui.painter(), console, PANEL, band, side, hidden / 24.);
            }
            if let Some((i, pos, drop)) = moving {
                if drop {
                    let to = self.strip_slot(i, pos.x, area, width);
                    reorder(self, i, to);
                    moving = None;
                    edit = None;
                } else {
                    let next = (offset + edge_pull(pos, seen).x).clamp(0., far);
                    if next != offset {
                        scroll.state.offset.x = next;
                        scroll.state.store(ui.ctx(), scroll.id);
                        ui.ctx().request_repaint();
                    }
                }
            }
            let (place, _) = ui.allocate_exact_size(vec2(width, tall), Sense::hover());
            let (ask, _) = self.channel_strip(ui, strip_at(place.min), count, &live);
            edit = ask.or(edit.take());
        });
        if let Some((track, target, ask)) = edit {
            self.asked(track, target, ask);
        }
    }

    /// Track `i`, or the master after the last track. Also tells where its
    /// name is dragged and whether it was let go there.
    fn channel_strip(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        i: usize,
        live: &Live,
    ) -> (Option<Asked>, Option<(Pos2, bool)>) {
        let mut edit = None;
        let mut held = None;
        let id = ui.id().with(("channel", i));
        let master = i == self.project.tracks.len();
        // A short strip gives the row of the effects key to the fader.
        const KEYS: f32 = 25.;
        let low = r.height() < 250.;
        let key = if low { 24. } else { 27. };
        let c = if master {
            AMBER
        } else {
            self.project.tracks[i]
                .strip_color
                .or(self.project.tracks[i].tint)
                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                .unwrap_or_else(|| color(i))
        };
        let center = r.center().x;
        let top = r.top();
        let bot = r.bottom();
        let p = ui.painter();
        let selected = !master && self.track_lit(i);
        let before = (!master).then(|| Mix::of(&self.project.tracks[i]));
        let metal = PANEL.lerp_to_gamma(RAISED, 0.47);
        let face = raised(
            p,
            r,
            7.into(),
            if selected {
                metal.lerp_to_gamma(c, 0.09)
            } else {
                metal
            },
            false,
        );
        if selected {
            p.rect_stroke(
                face,
                7.,
                Stroke::new(1.0_f32, metal.lerp_to_gamma(c, 0.54)),
                StrokeKind::Inside,
            );
        }
        p.rect_filled(
            Rect::from_min_size(face.min + vec2(9., 2.), vec2(face.width() - 18., 2.4)),
            1.,
            c,
        );
        let c = track_ink(c);
        let header = Rect::from_min_size(r.left_top(), vec2(r.width(), 33.));
        let caption;
        let name = if master {
            "Master"
        } else {
            let t = &self.project.tracks[i];
            caption = format!(
                "{}{}{}",
                if t.disabled { "OFF " } else { "" },
                if t.frozen.is_some() { "Frozen " } else { "" },
                t.name
            );
            &caption
        };
        let _owner = owner(name);
        let hit = ui
            .interact(header, id, Sense::click_and_drag())
            .named("Channel")
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(name);
        let ink = if hit.hovered() { c } else { FG };
        let mut title = text::LayoutJob::simple_singleline(
            name.to_owned(),
            bold(if r.width() < 89. { 11.5 } else { 13. }),
            ink,
        );
        title.wrap = text::TextWrapping::truncate_at_width(header.width() - 6.);
        let galley = p.layout_job(title);
        p.galley(
            ink_origin(&galley, pos2(center, top + 18.), Align::Center),
            galley,
            ink,
        );
        if hit.clicked() && !master {
            self.pick_track(i, &hit)
        }
        if !master && let Some(pos) = hit.interact_pointer_pos() {
            let drop = hit.drag_stopped_by(PointerButton::Primary);
            held = (drop || hit.dragged_by(PointerButton::Primary)).then_some((pos, drop));
        }
        self.strip_menu(&hit, i, master);
        let idx = (!master).then_some(i);
        let effects = if low {
            let x = if master { center } else { center + KEYS };
            Rect::from_center_size(pos2(x, bot - 16.), vec2(key, key))
        } else {
            Rect::from_center_size(
                pos2(center, top + 65.),
                vec2((r.width() - 10.).min(84.), 24.),
            )
        };
        if latch(
            ui,
            id.with("effects"),
            effects,
            if low { "FX" } else { "Effects" },
            idx.map_or(!self.project.master_fx.is_default(), |j| {
                !self.project.tracks[j].fx.is_default()
            }),
            c,
        )
        .clicked()
        {
            self.show_effects(idx);
        }

        let mark = idx.map_or(Mark::Master, |j| Mark::Mix(self.project.tracks[j].id.0));
        light(ui.painter(), face, 7., self.glow.level(mark));
        if let Mark::Mix(id) = mark {
            self.guide
                .spot(guide::Spot::Strip(id), face, ui.clip_rect());
        }
        let lane;
        let mut handle = (None, Target::Volume);
        let (value, reading) = if master {
            centered_text(
                ui.painter(),
                pos2(center, top + 42.),
                "STEREO",
                FontId::proportional(10.),
                DIM,
            );
            let lanes = &self.project.master_automation;
            lane = lanes.read(Target::Volume, live.beat);
            (&mut self.project.master_db, self.meters.master)
        } else {
            let t = &mut self.project.tracks[i];
            lane = t.automation.read(Target::Volume, live.beat);
            handle.0 = Some(t.id.0);
            let at = Rect::from_center_size(pos2(center, top + 42.), vec2(r.width() * 0.64, 18.));
            let written = t.automation.read(Target::Pan, live.beat);
            let on = (handle.0, Target::Pan);
            let ask = live.run(on, &mut t.pan, written, |v, auto, link| {
                pan(ui, id.with("pan"), at, v, c, auto, link)
            });
            if let Some(ask) = ask {
                edit = Some((Some(i), Target::Pan, ask));
            }
            toggle(
                ui,
                id.with("m"),
                pos2(center - if low { KEYS } else { 15. }, bot - 16.),
                key,
                "M",
                &mut t.mute,
                AMBER,
            );
            toggle(
                ui,
                id.with("s"),
                pos2(center + if low { 0. } else { 15. }, bot - 16.),
                key,
                "S",
                &mut t.solo,
                MINT,
            );
            (&mut t.volume_db, self.meters.track(t.id.0))
        };
        // The highest level has a row of its own under the pan or the effects key.
        // The same gain must land on the same row, including Master.
        let end = bot - 60.;
        let at = Rect::from_min_max(
            pos2(r.left(), top + if low { 69. } else { 98. }),
            pos2(r.right(), end),
        );
        let ask = live.run(handle, value, lane, |v, auto, link| {
            fader(ui, id.with("fader"), at, v, reading, c, auto, link)
        });
        let number = Rect::from_center_size(pos2(center + 20., at.top() - 10.), vec2(31., 13.));
        // Stay above the meter without leaving a narrow strip.
        let number = number.translate(vec2((r.right() - 3. - number.right()).min(0.), 0.));
        if meters::highest(ui, id.with("highest"), number, &reading, master) {
            self.meters.reset(handle.0);
        }
        if let Some(ask) = ask {
            edit = Some((idx, Target::Volume, ask));
        }
        let value = live.shown(handle, *value, lane);
        let db = if value <= -60. {
            "Off".into()
        } else {
            units::db(value)
        };
        let ink = if master { c } else { FG };
        value_text(
            ui.painter(),
            pos2(center, end + 19.),
            &db,
            ink,
            lane.is_some(),
        );
        if let Some(before) = before
            && i < self.project.tracks.len()
        {
            self.share_mix(i, before);
        }
        (edit, held)
    }
}

// Keep the trigger compact while giving parameter names room in the popup.
pub(crate) fn chooser(ui: &mut Ui, caption: &str, width: f32, show: impl FnOnce(&mut Ui)) {
    let button = ui
        .add_sized([width, 27.], InkButton::new(caption).dropdown().truncate())
        .on_hover_text(caption);
    Popup::menu(&button).width(228.).show(|ui| {
        ScrollArea::vertical().max_height(270.).show(ui, show);
    });
}
impl crate::model::BandKind {
    pub(crate) fn display_name(self) -> &'static str {
        match self {
            Self::Peak => "Peak",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::HighPass => "High pass",
            Self::LowPass => "Low pass",
            Self::Notch => "Notch",
        }
    }
    /// The other kinds only have a frequency and a width.
    pub(crate) fn uses_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }
}

#[test]
fn fader_marks_are_even_and_levels_read_back() {
    for (i, db) in MARKS.into_iter().enumerate() {
        assert!((fader_place(db) - i as f32 / GAPS).abs() < 1e-6, "{db}");
    }
    for tenth in -600..=120 {
        let db = tenth as f32 / 10.;
        assert!((fader_level(fader_place(db)) - db).abs() < 1e-3, "{db}");
    }
    assert_eq!((fader_place(20.), fader_place(-90.)), (0., 1.));
}
