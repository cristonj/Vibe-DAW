use super::*;
use Articulation::*;
const ARTS: [(Articulation, &str); 9] = [
    (Normal, ""),
    (Staccato, "•"),
    (Legato, "–"),
    (Accent, ">"),
    (Mute, "×"),
    (Slide, "/"),
    (Trill, "tr"),
    (Tremolo, "//"),
    (Pizzicato, "pz"),
];
pub(in crate::editor) fn fields(ui: &mut Ui, e: &mut Expression) {
    for (name, v, range) in [
        ("In ", &mut e.bend_from, -48.0..=48.),
        ("Out ", &mut e.bend_to, -48.0..=48.),
        ("Pressure ", &mut e.pressure, 0.0..=1.),
        ("Timbre ", &mut e.timbre, 0.0..=1.),
        ("Pan ", &mut e.pan, -1.0..=1.),
    ] {
        ui.add(number_key(
            DragValue::new(v)
                .range(range)
                .speed(if name == "In " || name == "Out " {
                    0.1
                } else {
                    0.01
                })
                .max_decimals(if name == "In " || name == "Out " {
                    1
                } else {
                    2
                })
                .prefix(name),
        ));
    }
    if e.articulation == Slide {
        ui.add(number_key(
            DragValue::new(&mut e.glide)
                .range(0.02..=1.)
                .speed(0.01)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.))
                .custom_parser(|s| Some(s.trim_end_matches('%').trim().parse::<f64>().ok()? / 100.))
                .prefix("Glide "),
        ))
        .on_hover_text("How much of the note its pitch takes to arrive");
    }
    let name = format!("{:?}", e.articulation);
    let choices = |ui: &mut Ui| {
        for (art, _) in ARTS {
            if ui
                .ink_selectable_value(&mut e.articulation, art, format!("{art:?}"))
                .clicked()
            {
                ui.close();
            }
        }
    };
    if ui.layout().main_dir() == Direction::LeftToRight {
        ui.ink_menu_button(name, choices);
    } else {
        tools_ui::submenu(ui, &name, choices);
    }
}
pub(super) fn inspector(ui: &mut Ui, s: &mut Studio) {
    if let Some(old) = s
        .note
        .and_then(|i| s.selected()?.notes.get(i))
        .map(|n| n.expression)
    {
        let mut new = old;
        fields(ui, &mut new);
        if new != old {
            apply(s, old, new);
        }
    }
}
pub(in crate::editor) fn apply(s: &mut Studio, old: Expression, new: Expression) {
    let ids = s.note_indices();
    let c = s.selected_mut().unwrap();
    for i in ids {
        let e = &mut c.notes[i].expression;
        macro_rules! patch {($($f:ident),*)=>{$(if old.$f!=new.$f{e.$f=new.$f;})*}}
        patch!(
            bend_from,
            bend_to,
            pressure,
            timbre,
            pan,
            articulation,
            glide
        );
    }
}
/// Cache against a shared note snapshot. Holding the Arc keeps pointer identity
/// reliable even if the editor swaps clips or an undo restores older content.
#[derive(Clone)]
pub(in crate::editor) struct Index {
    notes: SharedList<Note>,
    longest: Option<f32>,
    pub pitches: (u8, u8),
    pub slides: std::sync::Arc<[(f32, u8)]>,
}
impl Index {
    pub fn get(ui: &Ui, c: &Clip) -> Self {
        Self::cached(ui.ctx(), c)
    }
    pub fn cached(ctx: &Context, c: &Clip) -> Self {
        let id = Id::new(("clip note index", c.id.0));
        if let Some(index) = ctx.data(|d| d.get_temp::<Self>(id))
            && std::ptr::eq(index.notes.as_slice(), c.notes.as_slice())
        {
            return index;
        }
        let index = Self {
            notes: c.notes.clone(),
            pitches: c
                .notes
                .iter()
                .fold((127, 0), |(lo, hi), n| (lo.min(n.pitch), hi.max(n.pitch))),
            longest: c
                .notes
                .is_sorted_by(|a, b| a.start <= b.start)
                .then(|| c.notes.iter().map(|n| n.duration).fold(0., f32::max)),
            slides: slides(c).into(),
        };
        ctx.data_mut(|d| d.insert_temp(id, index.clone()));
        index
    }
    pub fn visible(&self, left: f32, right: f32, min_duration: f32) -> std::ops::Range<usize> {
        if let Some(longest) = self.longest {
            let a = self
                .notes
                .partition_point(|n| n.start + longest.max(min_duration) < left);
            let b = self.notes.partition_point(|n| n.start <= right);
            a.min(b)..b
        } else {
            0..self.notes.len()
        }
    }
}
fn slides(c: &Clip) -> Vec<(f32, u8)> {
    if !c.notes.iter().any(|n| n.expression.articulation == Slide) {
        return vec![];
    }
    let mut v: Vec<_> = c.notes.iter().map(|n| (n.start, n.pitch)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}
pub(super) fn paint(
    ui: &mut Ui,
    p: &Painter,
    r: Rect,
    n: &Note,
    selected: bool,
    id: Id,
    timeline: &[(f32, u8)],
) -> Option<Expression> {
    let mut e = n.expression;
    if e.articulation != Normal && r.width() > 10. {
        text(
            p,
            r.right_center() - vec2(if selected && r.width() > 27. { 15. } else { 4. }, 0.),
            Align2::RIGHT_CENTER,
            ARTS.iter().find(|a| a.0 == e.articulation).unwrap().1,
            11.,
            BASE,
        );
    }
    let mut interval = 0.;
    if e.articulation == Slide
        && let Some(i) = timeline.partition_point(|q| q.0 < n.start).checked_sub(1)
    {
        interval = timeline[i].1 as f32 - n.pitch as f32;
    }
    let a = e.bend_from + interval;
    let scale = (r.height() + 2.) * 0.35;
    // Both handles leave the edges free for resizing.
    let left = r.left_center() + vec2(9., -a * scale);
    let right = r.right_center() - vec2(9., e.bend_to * scale);
    if r.width() > 10. && (a != 0. || e.bend_to != 0.) {
        let ink = Stroke::new(1.6_f32, if selected { DIM } else { FG });
        if interval != 0. && e.glide < 1. {
            let points = (0..=24).map(|i| {
                let t = i as f32 / 24.;
                let bend = e.bend_from + (e.bend_to - e.bend_from) * t + e.slide(interval, t);
                pos2(lerp(left.x..=right.x, t), r.center().y - bend * scale)
            });
            p.add(Shape::line(points.collect(), ink));
        } else {
            let dx = vec2(r.width() * 0.28, 0.);
            p.add(epaint::CubicBezierShape::from_points_stroke(
                [left, left + dx, right - dx, right],
                false,
                Color32::TRANSPARENT,
                ink,
            ));
        }
    }
    let picks = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
    if selected && r.width() > 27. {
        for (start, pos) in [(true, left), (false, right)] {
            p.circle(pos, 3., BASE, Stroke::new(1_f32, FG));
            if picks {
                continue;
            }
            let h = ui
                .interact(
                    Rect::from_center_size(pos, vec2(8., 8.)),
                    id.with(start),
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeVertical);
            if h.dragged() {
                let v = if start {
                    &mut e.bend_from
                } else {
                    &mut e.bend_to
                };
                *v = (*v - h.drag_delta().y / scale).clamp(-48., 48.);
                return Some(e);
            }
        }
    }
    None
}
