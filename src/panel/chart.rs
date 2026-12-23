//! A bounded native chart. A reply can describe values, never execute code or fetch assets.
use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Bars,
    Line,
}

#[derive(Deserialize)]
struct Chart {
    title: String,
    kind: Kind,
    #[serde(default)]
    unit: String,
    labels: Vec<String>,
    values: Vec<f32>,
    before: Option<Vec<f32>>,
}

impl Chart {
    fn parse(json: &str) -> Option<Self> {
        if json.len() > 8192 {
            return None;
        }
        let chart: Self = serde_json::from_str(json).ok()?;
        let n = chart.values.len();
        ((2..=48).contains(&n)
            && chart.labels.len() == n
            && chart.before.as_ref().is_none_or(|v| v.len() == n)
            && chart
                .values
                .iter()
                .chain(chart.before.iter().flatten())
                .all(|x| x.is_finite() && x.abs() <= 1e9)
            && chart
                .labels
                .iter()
                .all(|s| s.len() <= 100 && !s.contains(char::is_control))
            && chart.title.len() <= 120
            && chart.unit.len() <= 16)
            .then_some(chart)
    }
    fn show(&self, ui: &mut Ui) {
        let n = self.values.len();
        let id = ui.next_auto_id().with(&self.title);
        let mut table = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
        frame(RAISED, 10, 9).corner_radius(10.).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 62.).max(1.);
                ui.add_sized([width, 24.], Label::new(title(&self.title, 13.)).truncate())
                    .on_hover_text(&self.title);
                if ui
                    .ink_small_button(if table { "Chart" } else { "Data" })
                    .clicked()
                {
                    table = !table;
                    ui.data_mut(|d| d.insert_temp(id, table));
                }
            });
            let label = |i: usize| {
                let from = self
                    .before
                    .as_ref()
                    .map(|v| format!("{} → ", v[i]))
                    .unwrap_or_default();
                format!(
                    "{}   {from}{} {}",
                    self.labels[i], self.values[i], self.unit
                )
            };
            if table {
                ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(175.)
                    .show(ui, |ui| {
                        for i in 0..n {
                            ui.add(Label::new(label(i)).wrap().selectable(true));
                        }
                    });
                return;
            }
            let (rect, hit) =
                ui.allocate_exact_size(vec2(ui.available_width(), 126.), Sense::hover());
            let r = Rect::from_min_max(rect.min + vec2(32., 8.), rect.max - vec2(4., 24.));
            if r.width() < 10. {
                return;
            }
            let p = ui.painter();
            let series = self
                .values
                .iter()
                .chain(self.before.iter().flatten())
                .copied();
            let zero = matches!(self.kind, Kind::Bars);
            let low = series
                .clone()
                .fold(if zero { 0. } else { f32::INFINITY }, f32::min);
            let high = series.fold(if zero { 0. } else { f32::NEG_INFINITY }, f32::max);
            let span = high - low;
            let step = r.width() / n as f32;
            let x = |i: usize| r.left() + step * (i as f32 + 0.5);
            let y = |v: f32| {
                if span < 1e-6 {
                    r.center().y
                } else {
                    r.bottom() - r.height() * (v - low) / span
                }
            };
            for j in 0..=4 {
                p.hline(
                    r.x_range(),
                    lerp(r.y_range(), j as f32 * 0.25),
                    Stroke::new(1_f32, Color32::from_white_alpha(18)),
                );
            }
            let tick = |at: Pos2, align: Align, label: String, width: f32| {
                let mut job =
                    text::LayoutJob::simple_singleline(label, FontId::proportional(10.5), DIM);
                job.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
                let g = p.layout_job(job);
                p.galley(ink_origin(&g, at, align), g, DIM);
            };
            for v in [low, (low + high) * 0.5, high] {
                tick(
                    pos2(r.left() - 5., y(v)),
                    Align::Max,
                    format!("{v:.1}"),
                    27.,
                );
                if span < 1e-6 {
                    break;
                }
            }
            let stride = (44. / step).ceil().max(1.) as usize;
            for i in (0..n).step_by(stride) {
                let w = (step * stride as f32).min(r.width());
                let at = r.left() + ((i as f32 + 0.5) * step).clamp(w / 2., r.width() - w / 2.);
                tick(
                    pos2(at, r.bottom() + 14.),
                    Align::Center,
                    self.labels[i].clone(),
                    w - 4.,
                );
            }
            if low <= 0. && high >= 0. {
                p.hline(
                    r.x_range(),
                    y(0.),
                    Stroke::new(1_f32, DIM.gamma_multiply(0.55)),
                );
            }
            let selected = hit
                .hover_pos()
                .map(|pos| (((pos.x - r.left()) / step) as usize).min(n - 1));
            if let Some(i) = selected {
                p.vline(x(i), r.y_range(), Stroke::new(1_f32, DIM));
            }
            let draw = |values: &[f32], color: Color32, offset: f32| {
                let point = |i: usize| pos2(x(i), y(values[i]));
                match self.kind {
                    Kind::Line => {
                        p.add(Shape::line(
                            (0..n).map(point).collect(),
                            Stroke::new(2_f32, color),
                        ));
                        for i in 0..n {
                            if selected == Some(i) || step >= 10. {
                                p.circle_filled(
                                    point(i),
                                    if selected == Some(i) { 4. } else { 2.5 },
                                    color,
                                );
                            }
                        }
                    }
                    Kind::Bars => {
                        let width =
                            (step * if self.before.is_some() { 0.36 } else { 0.68 }).min(40.);
                        for (i, &v) in values.iter().enumerate() {
                            let center = x(i) + offset * width;
                            let bar = Rect::from_two_pos(
                                pos2(center - width / 2., y(0.)),
                                pos2(center + width / 2., y(v)),
                            );
                            p.rect_filled(bar, 2., color);
                        }
                    }
                }
            };
            if let Some(previous) = &self.before {
                draw(previous, DIM, -0.55);
            }
            draw(
                &self.values,
                MINT,
                if self.before.is_some() { 0.55 } else { 0. },
            );
            if let Some(i) = selected {
                ui.add(Label::new(title(label(i), 12.)).truncate())
                    .on_hover_text(label(i));
            } else {
                ui.horizontal(|ui| {
                    if self.before.is_some() {
                        ui.label(title("Before", 11.5).color(DIM));
                        ui.label(title("After", 11.5).color(MINT));
                    }
                    ui.add(
                        Label::new(
                            RichText::new(format!("{}   ·   Hover for values", self.unit))
                                .size(11.)
                                .color(DIM),
                        )
                        .truncate(),
                    );
                });
            }
        });
    }
}

fn charts(source: &str) -> impl Iterator<Item = (std::ops::Range<usize>, Chart)> + '_ {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
    Parser::new(source)
        .into_offset_iter()
        .filter_map(move |(event, range)| {
            if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) = event
                && lang.as_ref() == "vibe-chart"
            {
                let (_, body) = source[range.clone()].split_once('\n')?;
                Some((range, Chart::parse(body.trim_end().strip_suffix("```")?)?))
            } else {
                None
            }
        })
}
pub(super) fn phone_charts(source: &str) -> impl Iterator<Item = serde_json::Value> + '_ {
    charts(source).map(|(_,c)|serde_json::json!({"kind":"chart","style":match c.kind {Kind::Bars=>"bars",Kind::Line=>"line"},"title":c.title,"unit":c.unit,"labels":c.labels,"values":c.values,"before":c.before}))
}
/// What a reply shows as more than running text.
enum Block {
    Chart(Chart),
    Table(markdown::Table),
}
pub(super) fn reply(ui: &mut Ui, source: &str) -> Response {
    let mut blocks: Vec<_> = Vec::new();
    if source.contains("vibe-chart") {
        blocks.extend(charts(source).map(|(r, c)| (r, Block::Chart(c))));
    }
    if source.contains('|') {
        blocks.extend(markdown::tables(source).map(|(r, t)| (r, Block::Table(t))));
    }
    if blocks.is_empty() {
        return ui.add(markdown::reply(source));
    }
    blocks.sort_by_key(|(range, _)| range.start);
    ui.vertical(|ui| {
        let mut start = 0;
        for (range, block) in blocks {
            let text = source[start..range.start].trim();
            if !text.is_empty() {
                ui.add(markdown::reply(text));
            }
            match block {
                Block::Chart(c) => c.show(ui),
                Block::Table(t) => t.show(ui),
            }
            start = range.end;
        }
        let tail = source[start..].trim();
        if !tail.is_empty() {
            ui.add(markdown::reply(tail));
        }
    })
    .response
}

#[test]
fn chart_requires_a_label_and_finite_value_per_point() {
    let sample = r#"{"title":"Levels","kind":"bars","labels":["Verse","Hook"],"values":[-18,-12]}"#;
    assert!(Chart::parse(sample).is_some());
    assert!(Chart::parse(&sample.replace("-18,-12", "1e99,0")).is_none());
    assert!(Chart::parse(&sample.replace("-18,-12", "0")).is_none());
}
