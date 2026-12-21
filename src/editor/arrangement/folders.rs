use super::*;
pub(super) struct Rows {
    pub positions: Vec<Option<f32>>,
    pub height: f32,
    groups: Vec<(usize, usize, f32, bool)>,
}
fn key(i: usize, name: &str) -> Id {
    Id::new(("fold", i, name))
}
impl Rows {
    pub fn new(ctx: &Context, p: &Project, row: f32) -> Self {
        let mut rows = Self {
            positions: vec![None; p.tracks.len()],
            height: 0.,
            groups: vec![],
        };
        let mut i = 0;
        while i < p.tracks.len() {
            let name = &p.tracks[i].folder;
            let mut end = i + 1;
            let mut folded = false;
            if !name.is_empty() {
                while end < p.tracks.len() && p.tracks[end].folder == *name {
                    end += 1
                }
                folded = ctx
                    .data(|d| d.get_temp::<bool>(key(i, name)))
                    .unwrap_or(false);
                rows.groups.push((i, end, rows.height, folded));
                rows.height += 26.;
            }
            if !folded {
                for y in &mut rows.positions[i..end] {
                    *y = Some(rows.height);
                    rows.height += row;
                }
            }
            i = end;
        }
        rows
    }
    pub fn target(&self, y: f32, row: f32) -> Option<usize> {
        self.positions
            .iter()
            .position(|pos| pos.is_some_and(|top| y >= top && y < top + row))
    }
    pub fn paint(&self, ui: &mut Ui, s: &mut Studio, x: f32, y: f32, width: f32) {
        for &(first, end, dy, folded) in &self.groups {
            let r = Rect::from_min_size(pos2(x, y + dy), vec2(width, 25.));
            if end > s.project.tracks.len() || !ui.is_rect_visible(r) {
                continue;
            }
            let name = &s.project.tracks[first].folder;
            let id = key(first, name);
            ui.painter().rect_filled(r, 3., RAISED);
            icon(
                ui.painter(),
                r.left_center() + vec2(14., 0.),
                if folded { Icon::Unfold } else { Icon::Collapse },
                DIM,
            );
            text(
                ui.painter(),
                r.left_center() + vec2(28., 0.),
                Align2::LEFT_CENTER,
                format!("{name}   ({})", end - first),
                12.,
                FG,
            );
            if ui.interact(r, id, Sense::click()).clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(id, !folded));
            }
            for (label, dx, solo) in [("M", 48., false), ("S", 20., true)] {
                let on = s.project.tracks[first..end]
                    .iter()
                    .all(|t| if solo { t.solo } else { t.mute });
                if latch(
                    ui,
                    id.with(label),
                    Rect::from_center_size(r.right_center() - vec2(dx, 0.), vec2(24., 22.)),
                    label,
                    on,
                    if solo { MINT } else { AMBER },
                )
                .clicked()
                {
                    s.arrange_edit(|p| {
                        for t in &mut p.tracks[first..end] {
                            if solo { t.solo = !on } else { t.mute = !on }
                        }
                        Ok("Changed folder playback".into())
                    });
                }
            }
        }
    }
}
