//! Follow playback across the page: the marker glides and the page stays still
//! until the next bar needs room.

use super::{layout::Page, rhythm::DIV};

/// Room kept before the bar at the left edge after a turn, in staff spaces.
const LEAD: f32 = 2.;
/// Whole pixels round the scroll by less than this.
const SLACK: f32 = 0.25;
/// Seconds a turn takes.
const TURN: f64 = 0.25;

impl Page {
    /// Where to draw the line: on each note exactly when it sounds, and never
    /// backward. A monotone cubic (Fritsch-Carlson) rounds the corners between
    /// notes, so the speed changes smoothly.
    pub fn marker(&self, beat: f32) -> f32 {
        let i = self.bars.partition_point(|b| b.beat <= beat).max(1) - 1;
        let origin = self.bars[i].beat;
        let tick = ((beat - origin) * DIV as f32).max(0.);
        // Two notes on either side decide the curve between the middle two.
        let mut knots: Vec<(f32, f32)> = vec![];
        for j in i.saturating_sub(1)..(i + 3).min(self.bars.len()) {
            let from = (self.bars[j].beat - origin) * DIV as f32;
            for (t, x) in self.path(j) {
                let t = from + t as f32;
                // A barline is both the end of one bar and the start of the next.
                if knots.last().is_none_or(|last| t > last.0 + 0.01) {
                    knots.push((t, x));
                }
            }
        }
        let k = knots.partition_point(|k| k.0 <= tick);
        if k == 0 || k == knots.len() {
            return knots[k.min(knots.len() - 1)].1;
        }
        let gap = |k: usize| knots[k + 1].0 - knots[k].0;
        let slope = |k: usize| (knots[k + 1].1 - knots[k].1) / gap(k);
        let tangent = |k: usize| {
            if k == 0 {
                return slope(0);
            }
            if k + 1 == knots.len() {
                return slope(k - 1);
            }
            let (a, b) = (slope(k - 1), slope(k));
            if a <= 0. || b <= 0. {
                return 0.;
            }
            let (wa, wb) = (2. * gap(k) + gap(k - 1), gap(k) + 2. * gap(k - 1));
            (wa + wb) / (wa / a + wb / b)
        };
        let k = k - 1;
        let h = gap(k);
        let t = (tick - knots[k].0) / h;
        let (t2, t3) = (t * t, t * t * t);
        knots[k].1 * (2. * t3 - 3. * t2 + 1.)
            + tangent(k) * h * (t3 - 2. * t2 + t)
            + knots[k + 1].1 * (3. * t2 - 2. * t3)
            + tangent(k + 1) * h * (t3 - t2)
    }
    /// How far to scroll when every beat is as wide: the page slides past a
    /// marker that stands still, at the speed the marker would have.
    pub fn slide(&self, beat: f32, view: f32) -> f32 {
        (self.marker(beat) - view * 0.3).clamp(0., (self.width - view).max(0.))
    }
    /// How far to scroll, given where the page is now. It stays put while the
    /// bar being played fits, then moves that bar to the left edge.
    pub fn still(&self, beat: f32, view: f32, now: f32) -> f32 {
        let i = self.bars.partition_point(|b| b.beat <= beat).max(1) - 1;
        let bar = &self.bars[i];
        let end = (self.width - view).max(0.);
        let (fits, target) = if bar.right - bar.left <= view - LEAD {
            let fits = bar.left >= now - SLACK && bar.right <= now + view + SLACK;
            (fits, bar.left - LEAD)
        } else {
            // A bar wider than the view turns inside the bar.
            let x = self.marker(beat);
            let fits = (now - SLACK..=now + view * 0.92).contains(&x);
            (fits, x - LEAD)
        };
        if fits { now } else { target }.clamp(0., end)
    }
}

/// The scroll while following, in staff spaces.
#[derive(Clone, Copy, Default)]
pub(super) struct Turner {
    /// The first bar on the page. Another one is a different page.
    first: u32,
    at: f32,
    from: f32,
    to: f32,
    began: f64,
}
impl Turner {
    /// Where the page rests, or will once it has turned.
    pub fn rest(&self) -> f32 {
        self.to
    }
    /// Someone else moved the page.
    pub fn place(&mut self, first: u32, at: f32) {
        *self = Self {
            first,
            at,
            from: at,
            to: at,
            began: f64::NEG_INFINITY,
        };
    }
    /// Head for a place, and say where the page is at this moment.
    pub fn go(&mut self, first: u32, target: f32, view: f32, time: f64) -> f32 {
        if first != self.first || (target - self.at).abs() > view * 2. {
            self.place(first, target);
        } else if (target - self.to).abs() > 0.01 {
            (self.from, self.to, self.began) = (self.at, target, time);
        }
        let t = ((time - self.began) / TURN).clamp(0., 1.) as f32;
        self.at = self.from + (self.to - self.from) * t * t * (3. - 2. * t);
        self.at
    }
}
