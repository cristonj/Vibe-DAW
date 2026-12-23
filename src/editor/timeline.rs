//! Meter-aware grid cells, ruler gestures and playback indicators.

use super::*;

/// Reset the edit grid at each downbeat. In a 7/8 bar, for example, a
/// quarter-note grid has three full cells and a final eighth-note cell.
pub(super) fn grid_cell(meter: &MeterMap, origin: f32, quarter: f32, step: f32) -> (f32, f32) {
    let q = quarter.clamp(origin, MAX_BEATS);
    let bar = meter.bar_at(q);
    let start = meter.bar_start(bar).max(origin);
    let left = start + ((q - start) / step).floor() * step;
    (left, (left + step).min(meter.bar_end(bar)))
}

/// Snap to the nearest cell boundary, taking the later one on ties.
pub(crate) fn snap_at(meter: &MeterMap, origin: f32, quarter: f32, step: f32) -> f32 {
    let (a, b) = grid_cell(meter, origin, quarter, step);
    if quarter - a < b - quarter { a } else { b }
}

pub(crate) fn timeline_grid(p: &Painter, meter: &MeterMap, r: Rect, ppb: f32, label_y: f32) {
    let x0 = r.left();
    let first = meter.bar_at((p.clip_rect().left() - x0) / ppb);
    let last = meter.bar_before((p.clip_rect().right().min(r.right()) - x0) / ppb);
    let mut label_end = p.clip_rect().left() - 1.;
    for bar in first..=last {
        let start = meter.bar_start(bar);
        let sig = meter.signature_at(start);
        let x = x0 + start * ppb;
        let change = (bar > 1 || sig != Signature::new(4, 4))
            && meter
                .changes()
                .binary_search_by_key(&bar, |m| m.bar)
                .is_ok();
        if x >= label_end {
            let name = if change && sig.length() * ppb >= 43. {
                format!("{bar}  {sig}")
            } else {
                bar.to_string()
            };
            label_end = x + 11. + name.len() as f32 * 6.5;
            text(
                p,
                pos2(x + 6., label_y),
                Align2::LEFT_CENTER,
                name,
                11.,
                if change { MINT } else { DIM },
            );
        }
        for i in 0..sig.numerator {
            let x = x + i as f32 * sig.unit() * ppb;
            let color = if i == 0 {
                if change {
                    MINT.gamma_multiply(0.5)
                } else {
                    BORDER
                }
            } else if sig.unit() * ppb >= 4. {
                Color32::from_rgb(25, 30, 44)
            } else {
                break;
            };
            line(p, pos2(x, r.top()), pos2(x, r.bottom()), color);
        }
    }
}

pub(super) fn pattern(meter: &MeterMap, quarter: f32) -> Clip {
    let bar = meter.bar_at(quarter).min(meter.bar_before(MAX_BEATS));
    let start = meter.bar_start(bar);
    Clip::new("Pattern", start, meter.bar_end(bar) - start)
}

impl Studio {
    /// A ruler drag is a single transport operation. Track the proposed beat
    /// visually, leaving the running renderer alone until the pointer is released.
    /// Re-seeking at UI refresh rate loops a few milliseconds of the same attack.
    pub(super) fn ruler_input(&mut self, hit: &Response, x0: f32, ppb: f32, start: f32) {
        let position = || {
            hit.interact_pointer_pos().map(|p| {
                snap_at(
                    self.transport_meter(),
                    start,
                    start + (p.x - x0) / ppb,
                    self.snap,
                )
            })
        };
        if hit.clicked() {
            if let Some(beat) = position() {
                self.seek(beat);
            }
        } else if hit.drag_started()
            || (self.scrubbing.is_some() && (hit.dragged() || hit.drag_stopped()))
        {
            self.scrubbing = position().or(self.scrubbing);
        }
    }
}

pub(super) fn playhead(p: &Painter, x: f32, y: f32, bottom: f32) {
    line(p, pos2(x, y), pos2(x, bottom), PLAYHEAD);
    p.add(Shape::convex_polygon(
        vec![pos2(x - 5., y), pos2(x + 5., y), pos2(x, y + 7.)],
        PLAYHEAD,
        Stroke::NONE,
    ));
}
