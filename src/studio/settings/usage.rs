//! Everything Vibe used with every provider, added up on this computer.
use super::providers::{count, short, turns};
use super::*;
use crate::panel::Standing;
use crate::providers::{
    Provider,
    ledger::{Ledger, Row, Spent},
};
use time::Date;

const SPANS: [(u16, &str); 3] = [(7, "7 days"), (30, "30 days"), (0, "All time")];
/// Bars drawn for all time.
const MOST: u16 = 90;

#[derive(Default)]
pub(super) struct Counted {
    ledger: Ledger,
    read: Option<Instant>,
    /// Index into `SPANS`.
    span: usize,
}
impl Counted {
    fn read(&mut self) {
        if self
            .read
            .is_none_or(|t| t.elapsed() > Duration::from_secs(3))
        {
            self.read = Some(Instant::now());
            self.ledger = Ledger::load();
        }
    }
    fn example(&mut self) {
        let Some(today) = crate::clock::today() else {
            return;
        };
        self.read = Some(Instant::now());
        self.ledger = Ledger::default();
        self.span = 1;
        for i in 0..30_u64 {
            for (k, (provider, model)) in [
                (Provider::OpenAI, "gpt-5.6-sol"),
                (Provider::Google, "gemini-neon"),
                (Provider::Claude, "claude-opus-5-6"),
            ]
            .into_iter()
            .enumerate()
            {
                let n = (i * 37 + k as u64 * 11) % 9;
                if n < 3 + k as u64 {
                    continue;
                }
                let spent = Spent {
                    turns: n,
                    input: n * 61_000,
                    cached: n * 47_000,
                    output: n * 2_100,
                    seconds: n * 74,
                };
                self.ledger.add(
                    today - time::Duration::days(29 - i as i64),
                    Row {
                        provider,
                        model: model.into(),
                        spent,
                    },
                );
            }
        }
    }
}
/// One hue each, told apart with any color vision.
fn hue(p: Provider) -> Color32 {
    match p {
        Provider::OpenAI => Color32::from_rgb(57, 135, 229),
        Provider::Google => Color32::from_rgb(210, 112, 31),
        Provider::Claude => VIOLET,
    }
}
fn time_spent(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{:.1} h", seconds as f64 / 3600.),
    }
}
fn tile(ui: &mut Ui, width: f32, value: &str, name: &str, note: &str) {
    let (r, hit) = ui.allocate_exact_size(vec2(width, 58.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 8., Color32::from_white_alpha(11));
    let at = r.left_top() + vec2(12., 21.);
    let g = p.layout_no_wrap(value.into(), bold(19.), FG);
    p.galley(ink_origin(&g, at, Align::Min), g, FG);
    let below = r.left_top() + vec2(12., 43.);
    text(p, below, Align2::LEFT_CENTER, name, 12., DIM);
    if !note.is_empty() {
        hit.on_hover_text(note);
    }
}
fn day_name(d: Date) -> String {
    format!("{} {}", &d.month().to_string()[..3], d.day())
}

impl Studio {
    pub(super) fn spent_today(&mut self, p: Provider) -> Spent {
        if self.capture.is_some() || cfg!(test) {
            self.book.usage.example();
        } else {
            self.book.usage.read();
        }
        crate::clock::today().map_or_else(Spent::default, |d| self.book.usage.ledger.on(d, p))
    }
    pub(super) fn usage_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.capture.is_some() || cfg!(test) {
            if self.book.usage.read.is_none() {
                self.book.usage.example();
            }
        } else {
            self.book.usage.read();
            if self.producer.account(Provider::OpenAI).standing == Standing::Connected {
                self.book.providers.ask(&ctx, Provider::OpenAI);
            }
        }
        let book = &mut self.book.usage;
        ui.horizontal(|ui| {
            ui.label(title("Used by Vibe", 15.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (i, (_, name)) in SPANS.iter().enumerate().rev() {
                    if tab(ui, name, book.span == i).clicked() {
                        book.span = i;
                    }
                }
            });
        });
        let Some(today) = crate::clock::today() else {
            return;
        };
        let days = SPANS[book.span].0;
        let from = (days > 0).then(|| today - time::Duration::days(i64::from(days) - 1));
        let rows = book.ledger.rows(from);
        if rows.is_empty() {
            ui.add_space(6.);
            label(
                ui,
                if book.ledger.since().is_some() {
                    "Nothing in this time. Look further back above."
                } else {
                    "Nothing yet. Counting starts with your next message to Producer."
                },
            );
        } else {
            let mut sum = Spent::default();
            rows.iter().for_each(|r| sum.add(r.spent));
            ui.add_space(2.);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                let w = (ui.available_width() - 24.) / 4.;
                let again = sum.cached as f64 / sum.input.max(1) as f64 * 100.;
                tile(ui, w, &sum.turns.to_string(), "Messages", "");
                tile(
                    ui,
                    w,
                    &count(sum.tokens()),
                    "Tokens",
                    &format!("{} read, {} written", count(sum.input), count(sum.output)),
                );
                tile(
                    ui,
                    w,
                    &format!("{again:.0}%"),
                    "Reused",
                    "Read from the provider’s cache, which counts far less against most plans.",
                );
                tile(ui, w, &time_spent(sum.seconds), "Time working", "");
            });
            let shown = if days > 0 {
                days
            } else {
                // All time, as far back as there is something to draw.
                let first = book.ledger.since().and_then(|s| {
                    Date::parse(s, &time::format_description::well_known::Iso8601::DATE).ok()
                });
                let age = first.map_or(0, |d| (today - d).whole_days() + 1);
                age.clamp(7, i64::from(MOST)) as u16
            };
            ui.add_space(6.);
            bars(ui, &book.ledger, today, shown);
            ui.add_space(8.);
            table(ui, &rows);
        }

        // Codex also tells what the whole account used, outside Vibe too.
        if let Some(r) = self.book.providers.report(Provider::OpenAI)
            && !r.days.is_empty()
        {
            group(ui, "Everything on your ChatGPT account");
            label(ui, "Codex in every app, as OpenAI counts it.");
            ui.add_space(2.);
            let within = |n: i64| -> u64 {
                let from = today - time::Duration::days(n - 1);
                r.days.iter().filter(|d| d.0 >= from).map(|d| d.1).sum()
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                let w = (ui.available_width() - 24.) / 4.;
                tile(ui, w, &count(within(1)), "Tokens today", "");
                tile(ui, w, &count(within(7)), "7 days", "");
                tile(ui, w, &count(within(30)), "30 days", "");
                if let Some(all) = r.lifetime {
                    tile(ui, w, &count(all), "All time", "");
                }
            });
        }
        ui.add_space(8.);
        label(
            ui,
            "Counted on this computer from what each provider reports. Only numbers and model names are kept.",
        );
    }
}

/// Tokens per day, one color per provider.
fn bars(ui: &mut Ui, ledger: &Ledger, today: Date, days: u16) {
    let n = usize::from(days);
    let date = |i: usize| today - time::Duration::days((n - 1 - i) as i64);
    let stacks: Vec<[Spent; 3]> = (0..n)
        .map(|i| Provider::ALL.map(|p| ledger.on(date(i), p)))
        .collect();
    let total = |s: &[Spent; 3]| s.iter().map(Spent::tokens).sum::<u64>();
    let most = stacks.iter().map(total).max().unwrap_or(0).max(1);
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 138.), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(44., 8.), rect.max - vec2(2., 20.));
    let p = ui.painter();
    for (share, value) in [(0., 0), (0.5, most / 2), (1., most)] {
        let y = lerp(plot.bottom()..=plot.top(), share);
        p.hline(
            plot.x_range(),
            y,
            Stroke::new(1_f32, Color32::from_white_alpha(18)),
        );
        let at = pos2(plot.left() - 7., y);
        text(p, at, Align2::RIGHT_CENTER, count(value), 11., DIM);
    }
    let step = plot.width() / n as f32;
    let width = (step * 0.7).clamp(2., 24.);
    let near = hit
        .hover_pos()
        .filter(|at| at.x >= plot.left())
        .map(|at| (((at.x - plot.left()) / step) as usize).min(n - 1));
    if let Some(i) = near {
        let x = plot.left() + step * i as f32;
        let band = Rect::from_x_y_ranges(x..=x + step, plot.y_range());
        p.rect_filled(band, 0., Color32::from_white_alpha(12));
    }
    for (i, stack) in stacks.iter().enumerate() {
        let x = plot.left() + step * (i as f32 + 0.5);
        let mut y = plot.bottom();
        for (provider, spent) in Provider::ALL.into_iter().zip(stack) {
            let h = plot.height() * spent.tokens() as f32 / most as f32;
            if h < 0.5 {
                continue;
            }
            // A thin gap keeps neighbours apart without relying on color.
            let top = y - h;
            let bar = Rect::from_x_y_ranges(
                x - width / 2.0..=x + width / 2.,
                top..=(y - 1.).max(top + 0.5),
            );
            p.rect_filled(bar, (width / 5.).min(2.), hue(provider));
            y = top;
        }
    }
    for i in [0, n / 2, n - 1] {
        let (x, align) = match i {
            0 => (plot.left(), Align2::LEFT_CENTER),
            i if i == n - 1 => (plot.right(), Align2::RIGHT_CENTER),
            i => (plot.left() + step * (i as f32 + 0.5), Align2::CENTER_CENTER),
        };
        let name = if i == n - 1 {
            "Today".into()
        } else {
            day_name(date(i))
        };
        text(p, pos2(x, plot.bottom() + 12.), align, name, 11., DIM);
    }
    if let Some(i) = near {
        hit.on_hover_ui_at_pointer(|ui| {
            ui.label(title(day_name(date(i)), 13.));
            let mut none = true;
            for (provider, spent) in Provider::ALL.into_iter().zip(stacks[i]) {
                if spent.turns > 0 {
                    none = false;
                    key(
                        ui,
                        provider,
                        &format!("{}   {}", short(provider), turns(spent)),
                    );
                }
            }
            if none {
                label(ui, "Nothing sent");
            }
        });
    }
}
/// A colored mark with its name in ordinary ink.
fn key(ui: &mut Ui, provider: Provider, name: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(9., 16.), Sense::hover());
        let mark = Rect::from_center_size(r.center(), vec2(9., 9.));
        ui.painter().rect_filled(mark, 2., hue(provider));
        ui.label(RichText::new(name).size(12.5));
    });
}
fn table(ui: &mut Ui, rows: &[Row]) {
    let width = ui.available_width();
    let columns = [0.60, 0.76, 0.90, 1.].map(|x| x * width);
    let mut draw = |cells: [String; 5], provider: Option<Provider>| {
        let (r, _) = ui.allocate_exact_size(vec2(width, 25.), Sense::hover());
        let p = ui.painter();
        let ink = if provider.is_some() { FG } else { DIM };
        let mut left = r.left();
        if let Some(provider) = provider {
            let mark = Rect::from_center_size(pos2(left + 5., r.center().y), vec2(9., 9.));
            p.rect_filled(mark, 2., hue(provider));
            left += 18.;
        }
        let [name, note, rest @ ..] = cells;
        let mut job = text::LayoutJob::default();
        let format = |color| TextFormat::simple(FontId::proportional(12.5), color);
        job.append(&name, 0., format(ink));
        job.append(&note, 8., format(DIM));
        job.wrap = text::TextWrapping::truncate_at_width(columns[0] - 90.);
        let g = p.layout_job(job);
        p.galley(pos2(left, r.center().y - g.size().y / 2.), g, ink);
        for (x, cell) in columns[1..].iter().zip(rest) {
            let at = pos2(r.left() + x, r.center().y);
            p.text(
                at,
                Align2::RIGHT_CENTER,
                cell,
                FontId::proportional(12.5),
                ink,
            );
        }
        line(
            p,
            r.left_bottom(),
            r.right_bottom(),
            Color32::from_white_alpha(16),
        );
    };
    draw(
        ["Model", "", "Messages", "Tokens", "Time"].map(String::from),
        None,
    );
    for r in rows.iter().take(12) {
        let model = if r.model.is_empty() {
            "Provider’s default".into()
        } else {
            crate::panel::model_name(&r.model)
        };
        draw(
            [
                model,
                short(r.provider).into(),
                r.spent.turns.to_string(),
                count(r.spent.tokens()),
                time_spent(r.spent.seconds),
            ],
            Some(r.provider),
        );
    }
}
