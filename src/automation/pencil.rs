//! Draw a curve by hand. A stroke replaces what it passes over and is thinned
//! to the few points that keep its shape.
use super::*;
use crate::studio::controllers::Pass;
use std::collections::BTreeMap;

/// Places on the timeline a stroke can tell apart, per quarter note.
const FINE: f32 = 256.;

#[derive(Clone)]
pub(super) struct Stroke {
    before: Option<AutomationLane>,
    samples: BTreeMap<i32, f32>,
    last: Pos2,
}
impl Stroke {
    fn new(t: &Track, plot: Plot, at: Pos2) -> Self {
        let before = t.automation.lane(plot.target).cloned().unwrap_or_else(|| {
            // The song before the stroke keeps the level it had.
            let base = Point::new(0., plot.target.base(t));
            AutomationLane {
                id: ObjectId::new(),
                target: plot.target,
                bypass: false,
                points: vec![base].into(),
            }
        });
        Self {
            before: Some(before),
            samples: BTreeMap::new(),
            last: at,
        }
    }
    /// Follow the pointer in a straight line, in either direction.
    fn to(&mut self, plot: Plot, at: Pos2) {
        let key = |x: f32| {
            let beat = ((x - plot.area.left()) / plot.ppb).clamp(0., MAX_BEATS);
            (beat * FINE).round() as i32
        };
        let (a, b) = (self.last, at);
        let (low, high) = (key(a.x.min(b.x)), key(a.x.max(b.x)));
        self.samples.retain(|k, _| !(low..=high).contains(k));
        let steps = (b.x - a.x).abs().ceil().max(1.) as usize;
        for n in 0..=steps {
            let p = a + (b - a) * (n as f32 / steps as f32);
            let height = (plot.area.bottom() - p.y) / plot.area.height();
            self.samples.insert(key(p.x), plot.target.value(height));
        }
        self.last = at;
    }
    fn store(&self, t: &mut Track, target: Target) {
        let points = self.samples.iter();
        let points = points.map(|(&k, &v)| Point::new(k as f32 / FINE, v));
        let pass = Pass {
            on: (None, target),
            before: self.before.clone(),
            points: points.collect(),
        };
        let lane = t.automation.lane_mut(target);
        lane.points = pass.lane(true).into();
    }
}
impl LaneEditor {
    /// True while a stroke is being drawn.
    pub(super) fn draw(&mut self, ui: &Ui, plot: Plot, t: &mut Track, hit: &Response) -> bool {
        if hit.drag_started_by(PointerButton::Primary)
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            self.selection = None;
            self.group.clear();
            self.stroke = Some(Stroke::new(t, plot, at).into());
        }
        let Some(mut stroke) = self.stroke.take() else {
            return false;
        };
        // Nothing changes on release, so the whole stroke is one undo step.
        if hit.dragged_by(PointerButton::Primary) {
            if let Some(at) = hit.interact_pointer_pos() {
                std::sync::Arc::make_mut(&mut stroke).to(plot, at);
                stroke.store(t, plot.target);
            }
            self.stroke = Some(stroke);
        }
        true
    }
}

#[test]
fn a_stroke_can_go_back_over_itself_and_keeps_the_rest() {
    let mut t = Track::new("Keys", Sound::Keys);
    let target = Target::Pan;
    t.automation.lane_mut(target).points = vec![Point::new(0., -1.), Point::new(16., -1.)].into();
    let area = Rect::from_min_size(Pos2::ZERO, vec2(1600., 100.));
    let plot = Plot {
        area,
        ppb: 100.,
        target,
    };
    let mut stroke = Stroke::new(&t, plot, pos2(400., 50.));
    stroke.to(plot, pos2(800., 0.));
    // Back to the left, along the bottom of the center line.
    stroke.to(plot, pos2(600., 50.));
    stroke.store(&mut t, target);
    t.automation.validate().unwrap();
    let lane = t.automation.lane(target).unwrap();
    assert!(lane.points.len() < 12, "{} points", lane.points.len());
    for (beat, value) in [
        (2., -1.),
        (3.9, -1.),
        (5., 0.25),
        (6., 0.),
        (7., 0.5),
        (8., 1.),
        (9., -1.),
        (15., -1.),
    ] {
        assert!(
            (lane.at(beat) - value).abs() < 0.03,
            "{beat}: {}",
            lane.at(beat)
        );
    }
}

#[test]
fn a_first_stroke_leaves_the_song_before_it_at_the_mixer_level() {
    let mut t = Track::new("Keys", Sound::Keys);
    t.volume_db = -9.;
    let area = Rect::from_min_size(Pos2::ZERO, vec2(1600., 144.));
    let plot = Plot {
        area,
        ppb: 100.,
        target: Target::Volume,
    };
    let mut stroke = Stroke::new(&t, plot, pos2(400., 24.));
    stroke.to(plot, pos2(500., 144.));
    stroke.store(&mut t, Target::Volume);
    let lane = t.automation.lane(Target::Volume).unwrap();
    assert_eq!((lane.at(1.), lane.at(5.)), (-9., -60.));
}
