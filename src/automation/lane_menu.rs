//! Automation point and lane commands anchored at the original click.

use super::*;
impl LaneEditor {
    pub(super) fn menu(
        &mut self,
        hit: &Response,
        plot: Plot,
        t: &mut Track,
        snap: f32,
        meter: &MeterMap,
    ) {
        let id = hit.id.with("lane position");
        if hit.secondary_clicked()
            && let Some(pos) = hit.interact_pointer_pos()
        {
            self.selection = None;
            if let Some(p) = plot.nearest(t, pos) {
                self.select(t, p);
            }
            hit.ctx
                .data_mut(|d| d.insert_temp(id, plot.point(pos, snap, meter)));
        }
        hit.context_menu(|ui| {
            let Some(point) = ui.data(|d| d.get_temp::<Point>(id)) else {
                return;
            };
            let target = self.target;
            let empty = t
                .automation
                .lane(target)
                .is_none()
                .then_some("Lane is empty");
            let full = t
                .automation
                .lane(target)
                .is_some_and(|l| l.points.len() >= MAX_LANE_POINTS);
            if menu_item(ui, "Add point here", full.then_some("Point limit reached")) {
                self.insert(t, point);
            }
            if let Some(i) = self.selected(t) {
                let mut p = t.automation.lane(target).unwrap().points[i];
                let old = p;
                number_entry(ui, "Set point value…", &mut p.value, target.range());
                if old != p {
                    self.move_point(t, p);
                }
                if menu_item(ui, "Delete point", None) {
                    self.remove(t);
                }
            }
            if menu_item(ui, "Reset lane", empty) {
                let base = target.base(t);
                for p in t.automation.lane_mut(target).points.iter_mut() {
                    p.value = base;
                }
                self.selection = None;
            }
            if menu_item(ui, "Clear lane", empty) {
                t.automation.clear(target);
                self.selection = None;
            }
        });
    }
}
