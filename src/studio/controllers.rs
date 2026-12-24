//! Knobs and faders of a plugged-in controller, and writing moves into
//! automation while the song plays.
use super::*;

/// A controller sends no release. It has let go after this long.
const LET_GO: Duration = Duration::from_millis(400);
/// A written move glides back to the older curve over this many beats.
const RETURN: f32 = 0.25;
/// The time a sudden change takes.
const STEP: f32 = 0.01;
/// How far a written curve may stray, as a share of the control's range.
const STRAY: f32 = 0.004;

/// One mixer control. None is the master.
pub(crate) type Handle = (Option<u64>, AutomationTarget);

/// A lane being written.
pub(crate) struct Pass {
    pub on: Handle,
    pub before: Option<AutomationLane>,
    pub points: Vec<AutomationPoint>,
}

#[derive(Default)]
pub(crate) struct Controllers {
    /// Moves are written into automation while the song plays.
    pub write: bool,
    learn: Option<Handle>,
    pub(super) moved: Option<std::time::Instant>,
    passes: Vec<Pass>,
    beat: f32,
}

impl Controllers {
    /// The pass that writes a control. A new one starts at the value its lane,
    /// or the resting control, has at `from`.
    fn pass(
        &mut self,
        on: Handle,
        lane: Option<&AutomationLane>,
        base: f32,
        from: f32,
    ) -> &mut Pass {
        let known = self.passes.iter().position(|p| p.on == on);
        let i = known.unwrap_or_else(|| {
            let lane = lane.filter(|l| !l.bypass);
            let value = lane.map_or(base, |l| l.at(from));
            self.passes.push(Pass {
                on,
                before: lane.cloned(),
                points: vec![AutomationPoint::new(from, value)],
            });
            self.passes.len() - 1
        });
        &mut self.passes[i]
    }
}

/// What a mixer control needs to know to draw itself in one frame.
#[derive(Clone, Default)]
pub(crate) struct Live {
    pub beat: f32,
    write: bool,
    held: Vec<Handle>,
    links: Vec<ControllerLink>,
}
impl Live {
    fn link(&self, on: Handle) -> Option<u8> {
        self.links
            .iter()
            .find(|l| (l.track.map(|t| t.0), l.target) == on)
            .map(|l| l.number)
    }
    /// The value a control shows: its lane, unless a hand is on it.
    pub fn shown(&self, on: Handle, base: f32, lane: Option<f32>) -> f32 {
        lane.filter(|_| !self.held.contains(&on)).unwrap_or(base)
    }
    /// Runs a control. It gets its value, the lane that locks it and the
    /// linked controller. While writing, a lane does not lock the control.
    pub fn run<T>(
        &self,
        on: Handle,
        value: &mut f32,
        lane: Option<f32>,
        control: impl FnOnce(&mut f32, Option<f32>, Option<Option<u8>>) -> T,
    ) -> T {
        let link = Some(self.link(on));
        if !self.write || lane.is_none() {
            return control(value, lane, link);
        }
        let shown = self.shown(on, *value, lane);
        let mut next = shown;
        let result = control(&mut next, None, link);
        if next != shown {
            *value = next;
        }
        result
    }
}

fn track(p: &Project, id: u64) -> Option<&Track> {
    p.tracks.iter().find(|t| t.id.0 == id)
}

/// Where a control's track is now, or `MASTER`.
fn place(p: &Project, on: Handle) -> Option<usize> {
    match on.0 {
        None => Some(MASTER),
        Some(id) => p.tracks.iter().position(|t| t.id.0 == id),
    }
}

/// The part of a lane before a beat, ending with the value it has there.
fn until(lane: &AutomationLane, beat: f32) -> Vec<AutomationPoint> {
    let n = lane.points.partition_point(|p| p.beat < beat);
    let mut out = lane.points[..n].to_vec();
    if let (Some(&a), Some(b)) = (out.last(), lane.points.get(n)) {
        eased(lane, a, *b, a.beat, beat, &mut out);
    }
    out
}
/// The part of a lane from a beat on, starting with the value it has there.
fn since(lane: &AutomationLane, beat: f32) -> Vec<AutomationPoint> {
    let n = lane.points.partition_point(|p| p.beat <= beat);
    let mut out = vec![];
    if n < lane.points.len() {
        out.push(AutomationPoint::new(beat, lane.at(beat)));
        if n > 0 {
            let a = lane.points[n - 1];
            out[0].curve = a.curve;
            eased(lane, a, lane.points[n], beat, lane.points[n].beat, &mut out);
        }
        out.extend_from_slice(&lane.points[n..]);
    }
    out
}
/// Part of an eased segment is not itself eased. Follow it in short lines.
fn eased(
    lane: &AutomationLane,
    a: AutomationPoint,
    b: AutomationPoint,
    from: f32,
    to: f32,
    out: &mut Vec<AutomationPoint>,
) {
    if matches!(a.curve, Curve::Linear | Curve::Hold) || (from == a.beat && to == b.beat) {
        return;
    }
    if let Some(p) = out.last_mut() {
        p.curve = Curve::Linear;
    }
    for i in 1..12 {
        let beat = from + (to - from) * i as f32 / 12.;
        if out.last().is_some_and(|p| p.beat < beat) && beat < to {
            out.push(AutomationPoint::new(beat, lane.at(beat)));
        }
    }
}

/// Drop points a straight line already passes through.
fn thin(target: AutomationTarget, points: &mut Vec<AutomationPoint>, stray: f32) {
    if points.len() < 3 {
        return;
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    *keep.last_mut().unwrap() = true;
    let at = |i: usize| target.normalize(points[i].value);
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        let slope = (at(b) - at(a)) / (points[b].beat - points[a].beat);
        let far = (a + 1..b)
            .map(|i| {
                let line = at(a) + slope * (points[i].beat - points[a].beat);
                (i, (at(i) - line).abs())
            })
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, away)) = far
            && away > stray
        {
            keep[i] = true;
            spans.extend([(a, i), (i, b)]);
        }
    }
    let mut keep = keep.into_iter();
    points.retain(|_| keep.next().unwrap());
}

impl Pass {
    fn end(&self) -> f32 {
        self.points.last().map_or(0., |p| p.beat)
    }
    fn push(&mut self, beat: f32, value: f32) {
        match self.points.last_mut() {
            Some(p) if beat <= p.beat => p.value = value,
            _ => self.points.push(AutomationPoint::new(beat, value)),
        }
        // A long ride stays small while it is written.
        if self.points.len().is_multiple_of(512) {
            thin(self.on.1, &mut self.points, STRAY / 2.);
        }
    }
    /// The whole lane, with this pass in it.
    pub fn lane(&self, done: bool) -> Vec<AutomationPoint> {
        let mut stray = STRAY;
        loop {
            let mut written = self.points.clone();
            if done {
                thin(self.on.1, &mut written, stray);
            }
            let end = self.end();
            let mut out = vec![];
            let mut rest = vec![];
            if let Some(old) = &self.before {
                let start = written[0].beat;
                out = until(old, start);
                // Start with a step, not a ramp from wherever the last point was.
                let (was, step) = (old.at(start), start - STEP);
                if was != written[0].value && step > out.last().map_or(0., |p| p.beat) {
                    out.push(AutomationPoint::new(step, was));
                }
                let next = old.points.iter().find(|p| p.beat > end).map(|p| p.beat);
                if let Some(next) = next {
                    rest = since(old, if done { next.min(end + RETURN) } else { next });
                }
            }
            if !done && !rest.is_empty() {
                // What was already rendered ahead must not bend to the old curve.
                written.last_mut().unwrap().curve = Curve::Hold;
            }
            out.extend(written);
            out.extend(rest);
            if out.len() <= MAX_LANE_POINTS || stray > 1. {
                out.truncate(MAX_LANE_POINTS);
                return out;
            }
            stray *= 2.;
            if !done {
                return self.lane(true);
            }
        }
    }
    fn store(&self, p: &mut Project, done: bool) {
        let Some(lanes) = place(p, self.on).and_then(|i| p.lanes_mut(i)) else {
            return;
        };
        let lane = lanes.lane_mut(self.on.1);
        lane.points = self.lane(done).into();
        lane.bypass = false;
    }
}

impl Studio {
    pub(crate) fn live(&self) -> Live {
        Live {
            beat: self.cursor_beat(),
            write: self.controls.write && self.playing,
            held: self.controls.passes.iter().map(|p| p.on).collect(),
            links: self.project.controllers.clone(),
        }
    }
    /// A hand is on a controller, so its moves belong to one undo step.
    pub(super) fn riding(&self) -> bool {
        self.controls.moved.is_some()
    }
    fn control_name(&self, on: Handle) -> String {
        let Some(id) = on.0 else {
            return "Master volume".into();
        };
        let name = track(&self.project, id).map_or("Track", |t| t.name.as_str());
        format!("{name} · {}", on.1.label())
    }
    /// Carry out a choice from a control's menu.
    pub(crate) fn asked(&mut self, index: Option<usize>, target: AutomationTarget, ask: Ask) {
        let id = match index {
            Some(i) => match self.project.tracks.get(i) {
                Some(t) => Some(t.id.0),
                None => return,
            },
            None => None,
        };
        let on = (id, target);
        match ask {
            Ask::Automation => {
                self.open_automation(index.unwrap_or(MASTER), target);
            }
            Ask::Learn => {
                if self.plugged.any() {
                    self.controls.learn = Some(on);
                } else {
                    let why = self.plugged.refusal();
                    self.status = why.unwrap_or("Plug in a MIDI controller first.").into();
                }
            }
            Ask::Unlink => {
                self.project
                    .controllers
                    .retain(|l| (l.track.map(|t| t.0), l.target) != on);
                self.status = format!("{} is no longer linked", self.control_name(on));
            }
        }
    }
    /// Moves the controls that the controller moved since the last frame.
    pub(super) fn controllers_tick(&mut self, ctx: &Context) {
        if let Some(on) = self.controls.learn {
            let mut open = !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            Area::new(Id::new("learn controller"))
                .order(Order::Foreground)
                .anchor(Align2::CENTER_BOTTOM, vec2(0., -46.))
                .show(ctx, |ui| {
                    glass_menu(ui).inner_margin(12.).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(title("Move a knob or fader", 14.));
                            ui.colored_label(DIM, format!("for {}", self.control_name(on)));
                            open &= !ui.ink_button("Cancel").clicked();
                        });
                    });
                });
            if !open {
                self.controls.learn = None;
            }
        }
        if self.controls.moved.is_some_and(|t| t.elapsed() >= LET_GO) {
            self.controls.moved = None;
        }
        for i in 0..self.plugged.fresh.len() {
            let [status, number, data] = self.plugged.fresh[i].1;
            // The pedal and the channel mode messages belong to playing.
            if status >> 4 != 0xb || number == 64 || number >= 120 {
                continue;
            }
            let channel = status & 15;
            if let Some(on) = self.controls.learn.take() {
                let links = &mut self.project.controllers;
                links.retain(|l| {
                    (l.channel, l.number) != (channel, number)
                        && (l.track.map(|t| t.0), l.target) != on
                });
                if links.len() >= MAX_LINKS {
                    links.remove(0);
                }
                links.push(ControllerLink {
                    channel,
                    number,
                    track: on.0.map(HexId),
                    target: on.1,
                });
                self.status = format!("Controller {number} moves {}", self.control_name(on));
                // The first message only says which knob it is.
                continue;
            }
            let Some(link) = self
                .project
                .controllers
                .iter()
                .find(|l| (l.channel, l.number) == (channel, number))
                .copied()
            else {
                continue;
            };
            let value = link.value(data);
            match link.track {
                None => self.project.master_db = value,
                Some(id) => {
                    let Some(t) = self.project.tracks.iter_mut().find(|t| t.id.0 == id.0) else {
                        continue;
                    };
                    if !link.target.set(t, value) {
                        self.status = format!("{} has no {} to move", t.name, link.target.label());
                        continue;
                    }
                }
            }
            self.controls.moved = Some(std::time::Instant::now());
        }
        if self.controls.moved.is_some() {
            ctx.request_repaint_after(LET_GO);
        }
    }
    /// Writes what moved in this frame into automation.
    pub(super) fn write_tick(&mut self, before: &Project, down: bool) {
        let beat = self.beat.clamp(0., MAX_BEATS);
        let last = std::mem::replace(&mut self.controls.beat, beat);
        let writing = self.controls.write && self.playing && self.scrubbing.is_none();
        if !writing && self.controls.passes.is_empty() {
            return;
        }
        // The loop came around, or the song was moved.
        let turned = beat < last || beat > last + 8.;
        if turned || !writing {
            for pass in &self.controls.passes {
                pass.store(&mut self.project, true);
            }
        }
        if !writing {
            self.controls.passes.clear();
            return;
        }
        if turned {
            for pass in &mut self.controls.passes {
                let value = pass.points.last().map_or(0., |p| p.value);
                pass.before = place(&self.project, pass.on)
                    .and_then(|i| self.project.lanes(i)?.lane(pass.on.1))
                    .cloned();
                pass.points = vec![AutomationPoint::new(beat, value)];
            }
        }
        if *before != self.project {
            let from = if turned { beat } else { last };
            let volume = AutomationTarget::Volume;
            if before.master_db != self.project.master_db {
                let lane = before.master_automation.lane(volume);
                self.controls
                    .pass((None, volume), lane, before.master_db, from)
                    .push(beat, self.project.master_db);
            }
            for t in &self.project.tracks {
                let Some(old) = track(before, t.id.0) else {
                    continue;
                };
                for target in AutomationTarget::all(t) {
                    let on = (Some(t.id.0), target);
                    let value = target.base(t);
                    if target.base(old) == value
                        || (matches!(target, AutomationTarget::EqGain(_))
                            && old.fx.eq.len() != t.fx.eq.len())
                    {
                        continue;
                    }
                    self.controls
                        .pass(on, old.automation.lane(target), target.base(old), from)
                        .push(beat, value);
                }
            }
        }
        let held = down || self.riding();
        for pass in &mut self.controls.passes {
            // A control that is held still keeps writing its value.
            let value = pass.points.last().map_or(0., |p| p.value);
            pass.push(beat, value);
            pass.store(&mut self.project, !held);
        }
        if !held {
            self.controls.passes.clear();
        }
    }
    pub(super) fn writing_pass(&self) -> bool {
        !self.controls.passes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AutomationTarget::*;

    fn studio() -> Studio {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
        s.plugged.example();
        s
    }
    fn send(s: &mut Studio, message: [u8; 3]) {
        let ctx = Context::default();
        theme(&ctx);
        s.plugged.fresh = vec![(std::time::Instant::now(), message)];
        let _ = ctx.run(Default::default(), |ctx| s.controllers_tick(ctx));
        s.plugged.fresh.clear();
    }
    /// Plays from `from` in steps, moving pan with `path`.
    fn ride(s: &mut Studio, from: f32, to: f32, path: impl Fn(f32) -> f32) {
        s.controls.write = true;
        s.playing = true;
        s.beat = from;
        s.controls.beat = from;
        let steps = ((to - from) / 0.03).round() as usize;
        for i in 1..=steps {
            let before = s.project.clone();
            s.beat = from + (to - from) * i as f32 / steps as f32;
            s.project.tracks[0].pan = path(s.beat);
            s.write_tick(&before, i < steps);
            s.project.validate().unwrap();
        }
    }

    #[test]
    fn a_learned_knob_moves_its_control_and_nothing_else() {
        let mut s = studio();
        s.asked(Some(1), Volume, Ask::Learn);
        send(&mut s, [0xb2, 64, 127]);
        assert!(s.project.controllers.is_empty(), "the pedal is not a knob");
        let before = s.project.tracks[1].volume_db;
        send(&mut s, [0xb2, 21, 90]);
        assert_eq!(s.project.controllers.len(), 1);
        assert_eq!(s.project.tracks[1].volume_db, before);
        send(&mut s, [0xb2, 21, 127]);
        assert_eq!(s.project.tracks[1].volume_db, 12.);
        send(&mut s, [0xb2, 21, 0]);
        assert_eq!(s.project.tracks[1].volume_db, -60.);
        send(&mut s, [0xb3, 21, 127]);
        assert_eq!(s.project.tracks[1].volume_db, -60., "another channel");
        assert!(s.riding());

        // One knob has one job, and one control one knob.
        s.asked(None, Volume, Ask::Learn);
        send(&mut s, [0xb2, 21, 1]);
        assert_eq!(s.project.controllers.len(), 1);
        send(&mut s, [0xb2, 21, 127]);
        assert_eq!(s.project.master_db, 12.);
        s.project.validate().unwrap();
        assert!(s.project.modern());
        let json = serde_json::to_value(&s.project).unwrap();
        let back: Project = serde_json::from_value(json).unwrap();
        assert_eq!(back.controllers, s.project.controllers);
        s.asked(None, Volume, Ask::Unlink);
        assert!(s.project.controllers.is_empty());
    }

    #[test]
    fn moves_become_a_short_curve_that_follows_the_hand() {
        let mut s = studio();
        s.project.tracks[0].pan = 0.;
        let path = |b: f32| ((b - 4.) * 0.7).sin() * 0.8;
        ride(&mut s, 4., 12., path);
        let lane = s.project.tracks[0].automation.lane(Pan).unwrap();
        assert!(lane.points.len() < 60, "{} points", lane.points.len());
        for i in 1..80 {
            let b = 4. + i as f32 / 10.;
            assert!((lane.at(b) - path(b)).abs() < 0.03, "{b}");
        }
        assert_eq!(lane.at(0.), 0., "the song before it stays the same");
        assert!(!s.writing_pass());
    }

    #[test]
    fn writing_over_a_lane_leaves_the_rest_of_it_alone() {
        for curve in [Curve::Linear, Curve::Hold, Curve::Smooth, Curve::EaseIn] {
            let mut s = studio();
            let mut first = AutomationPoint::new(0., -0.5);
            first.curve = curve;
            let lane = s.project.tracks[0].automation.lane_mut(Pan);
            lane.points = vec![first, AutomationPoint::new(16., 0.5)].into();
            let old = lane.clone();
            ride(&mut s, 6., 8., |_| 0.9);
            let new = s.project.tracks[0].automation.lane(Pan).unwrap();
            for i in 0..160 {
                let b = i as f32 / 10.;
                if b < 5.9 || b > 8.3 {
                    let (a, c) = (old.at(b), new.at(b));
                    assert!((a - c).abs() < 0.012, "{curve:?} at {b}: {a} {c}");
                }
            }
            assert_eq!(new.at(7.), 0.9);
        }
    }

    #[test]
    fn a_loop_turns_around_under_a_held_control() {
        let mut s = studio();
        ride(&mut s, 0., 4., |_| 0.4);
        let before = s.project.clone();
        s.beat = 3.9;
        s.controls.beat = 3.9;
        s.project.tracks[0].pan = 0.7;
        s.write_tick(&before, true);
        for beat in [0.1, 0.5, 1.] {
            let before = s.project.clone();
            s.beat = beat;
            s.write_tick(&before, true);
            s.project.validate().unwrap();
        }
        let before = s.project.clone();
        s.playing = false;
        s.write_tick(&before, false);
        s.project.validate().unwrap();
        let lane = s.project.tracks[0].automation.lane(Pan).unwrap();
        assert!((lane.at(0.5) - 0.7).abs() < 0.01);
        assert!((lane.at(2.) - 0.4).abs() < 0.01);
        assert!((lane.at(3.95) - 0.7).abs() < 0.01);
    }

    #[test]
    fn nothing_is_written_unless_asked_and_playing() {
        for (write, playing) in [(false, true), (true, false)] {
            let mut s = studio();
            s.controls.write = write;
            s.playing = playing;
            let before = s.project.clone();
            s.project.tracks[0].pan = 0.3;
            s.write_tick(&before, true);
            assert!(s.project.tracks[0].automation.lane(Pan).is_none());
        }
    }

    #[test]
    fn the_master_fader_writes_its_own_lane() {
        let mut s = studio();
        let before = s.project.clone();
        s.controls.write = true;
        s.playing = true;
        (s.beat, s.controls.beat) = (4., 3.9);
        s.project.master_db = -20.;
        s.write_tick(&before, false);
        s.project.validate().unwrap();
        let lane = s.project.master_automation.lane(Volume).unwrap();
        assert_eq!((lane.at(0.), lane.at(8.)), (0., -20.));
        s.asked(None, Volume, Ask::Automation);
        assert!(s.lane.master && s.dock == Dock::Automation);
        s.select(0, None);
        assert!(!s.lane.master);
    }
}
