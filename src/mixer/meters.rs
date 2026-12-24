//! What the level meters show: the sound now, the peak that lingers and the
//! highest since someone last looked.
use super::*;
use crate::audio;
use std::collections::HashMap;

/// Seconds a peak stays before it falls.
const HOLD: f32 = 1.5;

/// One channel's meter.
#[derive(Clone, Copy, Default)]
pub(crate) struct Reading {
    pub now: [f32; 2],
    pub held: [f32; 2],
    left: [f32; 2],
    /// The highest level since the last reset.
    pub highest: f32,
}
impl Reading {
    fn hear(&mut self, new: [f32; 2], highest: f32, dt: f32) {
        // Release is time-based so a faster monitor does not shorten the tail.
        let release = (-7.67 * dt).exp();
        for (i, new) in new.into_iter().enumerate() {
            self.now[i] = new.max(self.now[i] * release);
            self.left[i] -= dt;
            if new >= self.held[i] {
                (self.held[i], self.left[i]) = (new, HOLD);
            } else if self.left[i] < 0. {
                self.held[i] = self.now[i].max(self.held[i] * (-2.5 * dt).exp());
            }
        }
        self.highest = self.highest.max(highest);
    }
    /// The louder side.
    pub fn level(&self) -> f32 {
        self.now[0].max(self.now[1])
    }
    /// It went over 0 dB and nobody has reset it.
    pub fn over(&self) -> bool {
        self.highest > 1.
    }
    fn rest(&mut self) {
        *self = Self {
            highest: self.highest,
            ..Self::default()
        };
    }
}
#[derive(Default)]
pub(crate) struct Meters {
    tracks: HashMap<u64, Reading>,
    pub master: Reading,
    /// Decibels the gate, compressor and limiter take off, on the track whose
    /// effects are open and on the master.
    pub cut: [[f32; 3]; 2],
    order: Vec<u64>,
    settle: f32,
}
impl Meters {
    pub fn track(&self, id: u64) -> Reading {
        self.tracks.get(&id).copied().unwrap_or_default()
    }
    /// Show new levels. `ids` are the song's tracks in order.
    pub fn hear(&mut self, ids: impl Iterator<Item = u64>, l: &audio::Levels, dt: f32) {
        let order: Vec<_> = ids.collect();
        if order != self.order {
            // Sound already on its way still counts the tracks in the old order.
            if !self.order.is_empty() {
                self.settle = 0.3;
            }
            self.tracks.retain(|id, _| order.contains(id));
            self.order = order;
        }
        self.settle = (self.settle - dt).max(0.);
        for (i, id) in self.order.iter().enumerate() {
            let new = if self.settle > 0. {
                [0.; 2]
            } else {
                l.tracks.get(i).copied().unwrap_or_default()
            };
            let reading = self.tracks.entry(*id).or_default();
            reading.hear(new, new[0].max(new[1]), dt);
        }
        self.master.hear(l.mix, l.over, dt);
        let release = (-10. * dt).exp();
        for (a, new) in self.cut.iter_mut().flatten().zip(l.cut.iter().flatten()) {
            *a = new.max(*a * release);
        }
    }
    /// Playback stopped. What it reached stays to be read.
    pub fn stop(&mut self) {
        self.tracks.values_mut().for_each(Reading::rest);
        self.master.rest();
        self.cut = Default::default();
        self.settle = 0.;
    }
    /// Forget the highest level of one track, or of the master.
    pub fn reset(&mut self, id: Option<u64>) {
        match id {
            Some(id) => {
                self.tracks.remove(&id);
            }
            None => self.master = Default::default(),
        }
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

pub(crate) fn decibels(level: f32) -> f32 {
    20. * level.max(1e-6).log10()
}
/// Left and right, each with a line where its peak was.
pub(super) fn stereo(p: &Painter, r: Rect, reading: &Reading) {
    p.rect_filled(r.expand(1.), 0., BASE);
    let width = (r.width() - 1.) * 0.5;
    for i in 0..2 {
        let bar = Rect::from_min_size(
            pos2(r.left() + i as f32 * (width + 1.), r.top()),
            vec2(width, r.height()),
        );
        level(p, bar, reading.now[i], true);
        let at = 1. + decibels(reading.held[i]) / 50.;
        if at > 0. {
            let y = bar.bottom() - bar.height() * at.min(1.);
            let line = Rect::from_min_size(pos2(bar.left(), y), vec2(width, 2.));
            p.rect_filled(line, 0., if at > 1. { PINK } else { FG });
        }
    }
}
/// The highest level as a number that lights up once it passes 0 dB, until
/// it is clicked.
pub(super) fn highest(ui: &mut Ui, id: Id, at: Rect, reading: &Reading, master: bool) -> bool {
    let hit = ui
        .interact(at.expand2(vec2(2., 4.)), id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let db = decibels(reading.highest);
    let known = db > -60.;
    let over = reading.over();
    let ink = if master { PINK } else { AMBER };
    let p = ui.painter();
    if over {
        p.rect_filled(at, 3., ink);
    } else if hit.hovered() || hit.has_focus() {
        p.rect_filled(at, 3., RAISED);
    }
    if known {
        let text = if db.abs() < 9.95 {
            units::signed(db, 1)
        } else {
            units::minus(format!("{db:.0}"))
        };
        let ink = if over { BASE } else { DIM };
        centered_text(p, at.center(), &text, bold(10.5), ink);
    } else {
        centered_text(p, at.center(), "–", bold(10.5), DIM);
    }
    let highest = units::signed_db(db);
    let about = match (known, over, master) {
        (false, ..) => "Highest level. Nothing has played yet.".into(),
        (_, false, _) => format!("Highest {highest}. Click to reset."),
        (_, _, true) => format!("Clipped. Highest {highest}. Click to reset."),
        // Tracks have room above 0 dB. Only the master can clip.
        (_, _, false) => format!("Over 0 dB. Highest {highest}. Click to reset."),
    };
    hit.widget_info(|| {
        let name = format!("Highest level · {about}");
        WidgetInfo::labeled(WidgetType::Button, true, called(&name))
    });
    hit.on_hover_text(about).clicked()
}
/// How many decibels an effect takes off, growing from the right.
pub(super) fn reduction(ui: &mut Ui, db: f32) {
    ui.add_space(6.);
    let (r, hit) = ui.allocate_exact_size(vec2(96., 6.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 2., RAISED);
    let part = (db / 24.).clamp(0., 1.);
    if part > 0.005 {
        let left = r.right() - r.width() * part;
        p.rect_filled(Rect::from_min_max(pos2(left, r.top()), r.max), 2., AMBER);
    }
    hit.on_hover_text("Gain reduction while the song plays, up to 24 dB");
    let text = if db < 0.05 {
        "0 dB".into()
    } else {
        units::db(-db)
    };
    ui.add_sized([58., 18.], Label::new(RichText::new(text).color(DIM)));
}

#[test]
fn a_peak_lingers_and_the_highest_stays_until_it_is_reset() {
    let mut m = Meters::default();
    let mut loud = audio::Levels::default();
    loud.tracks[1] = [0.2, 1.2];
    let ids = || [7, 8].into_iter();
    m.hear(ids(), &loud, 0.02);
    let quiet = audio::Levels::default();
    for _ in 0..50 {
        m.hear(ids(), &quiet, 0.02);
    }
    let r = m.track(8);
    assert!(r.now[1] < 0.01 && r.held == [0.2, 1.2] && r.over());
    assert!(!m.track(7).over());
    for _ in 0..150 {
        m.hear(ids(), &quiet, 0.02);
    }
    assert!(m.track(8).held[1] < 0.1);
    m.stop();
    assert_eq!(m.track(8).highest, 1.2);
    // The old order's sound must not light up the track that took its place.
    m.hear([8, 7].into_iter(), &loud, 0.02);
    assert!(!m.track(7).over() && m.track(8).over());
    m.reset(Some(8));
    assert!(!m.track(8).over());
}
