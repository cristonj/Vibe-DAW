//! One card per provider: its version and updates, who is signed in, and how
//! much of the plan is left.
use super::*;
use crate::panel::Standing;
use crate::providers::{Provider, Report, ledger::Spent, report};
use crate::updates::ClientUpdate;
use std::sync::{Arc, Mutex};

/// Plans move slowly. Opening the page again soon shows what is known.
const FRESH: Duration = Duration::from_secs(180);

#[derive(Clone, Default)]
enum Plan {
    #[default]
    Unknown,
    Asking(Option<Report>),
    Known(Report),
    Failed(String),
}
impl Plan {
    fn report(&self) -> Option<&Report> {
        match self {
            Self::Known(r) | Self::Asking(Some(r)) => Some(r),
            _ => None,
        }
    }
}
#[derive(Default)]
pub(super) struct Asked {
    plans: Arc<Mutex<[Plan; 3]>>,
    at: [Option<Instant>; 3],
    /// Waiting for a second click before signing a client out everywhere.
    leaving: Option<Provider>,
}
impl Asked {
    pub(super) fn report(&self, p: Provider) -> Option<Report> {
        self.plans.lock().unwrap()[p as usize].report().cloned()
    }
    pub(super) fn ask(&mut self, ctx: &Context, p: Provider) {
        let i = p as usize;
        if self.at[i].is_some_and(|t| t.elapsed() < FRESH) {
            return;
        }
        self.at[i] = Some(Instant::now());
        let (plans, ctx) = (self.plans.clone(), ctx.clone());
        {
            let mut plans = plans.lock().unwrap();
            plans[i] = Plan::Asking(plans[i].report().cloned());
        }
        std::thread::spawn(move || {
            let plan = match report(p) {
                Ok(r) => Plan::Known(r),
                Err(e) => Plan::Failed(format!("{e:#}")),
            };
            plans.lock().unwrap()[i] = plan;
            ctx.request_repaint();
        });
    }
    fn forget(&mut self, p: Provider) {
        self.at[p as usize] = None;
        self.plans.lock().unwrap()[p as usize] = Plan::Unknown;
    }
    pub(super) fn example(&mut self) {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let limits = |a: f32, b: f32| {
            [("5 hours", a, 9_000), ("Week", b, 320_000)]
                .map(|(name, used, wait)| crate::providers::Limit {
                    name: name.into(),
                    used,
                    resets: Some(now + wait),
                })
                .into()
        };
        let days = crate::clock::today().map(|today| {
            (0..30)
                .map(|i| {
                    let day = today - time::Duration::days(29 - i);
                    (day, (i as u64 * 7919) % 31 * 90_000)
                })
                .collect()
        });
        *self.plans.lock().unwrap() = [
            Plan::Known(Report {
                plan: Some("Plus".into()),
                limits: limits(0.42, 0.18),
                days: days.unwrap_or_default(),
                lifetime: Some(81_400_000),
            }),
            Plan::Known(Report {
                limits: limits(0.06, 0.93),
                ..Default::default()
            }),
            Plan::Known(Report {
                plan: Some("Max".into()),
                limits: limits(0.79, 0.35),
                ..Default::default()
            }),
        ];
    }
}

pub(super) fn short(p: Provider) -> &'static str {
    match p {
        Provider::OpenAI => "Codex",
        Provider::Google => "Antigravity",
        Provider::Claude => "Claude Code",
    }
}
/// "1.2M", easy to compare at a glance.
pub(super) fn count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{:.1}K", n as f64 / 1e3),
        10_000..1_000_000 => format!("{:.0}K", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{:.1}B", n as f64 / 1e9),
    }
}
pub(super) fn turns(s: Spent) -> String {
    format!(
        "{} message{} · {} tokens",
        s.turns,
        if s.turns == 1 { "" } else { "s" },
        count(s.tokens())
    )
}
/// How much of one limit is used, and when it starts over.
fn limit_bar(ui: &mut Ui, limit: &crate::providers::Limit) {
    let used = format!("{:.0}% used", limit.used * 100.);
    let resets = limit
        .resets
        .and_then(crate::clock::upcoming)
        .map(|t| format!("resets {t}"))
        .unwrap_or_default();
    let width = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(12.5), FG)
            .size()
            .x
    };
    let left = (width(&limit.name) + 12.).max(64.);
    let used_space = width(&used) + 12.;
    let reset_space = width(&resets) + 12.;
    let stacked = ui.available_width() < left + 40. + used_space + reset_space;
    let right = used_space + if stacked { 0. } else { reset_space };
    let (r, hit) = ui.allocate_exact_size(
        vec2(ui.available_width(), if stacked { 40. } else { 21. }),
        Sense::hover(),
    );
    let p = ui.painter();
    let mid = r.top() + 10.5;
    text(
        p,
        pos2(r.left(), mid),
        Align2::LEFT_CENTER,
        limit.name.clone(),
        12.5,
        FG,
    );
    let reset_y = if stacked { mid + 19. } else { mid };
    text(
        p,
        pos2(r.right(), reset_y),
        Align2::RIGHT_CENTER,
        resets,
        12.5,
        DIM,
    );
    let lane = Rect::from_min_max(
        pos2(r.left() + left, mid - 3.),
        pos2(r.right() - right, mid + 3.),
    );
    let ink = match limit.used {
        u if u >= 0.9 => PINK,
        u if u >= 0.75 => AMBER,
        _ => MINT,
    };
    p.rect_filled(lane, 3., Color32::from_white_alpha(22));
    if limit.used > 0.004 {
        let end = lane.width() * limit.used;
        let full = lane.with_max_x(lane.left() + end.max(4.));
        p.rect_filled(full, 3., ink);
    }
    text(
        p,
        pos2(lane.right() + 12., mid),
        Align2::LEFT_CENTER,
        used.clone(),
        12.5,
        FG,
    );
    hit.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Label, true, format!("{} {used}", limit.name))
    });
}

impl Studio {
    /// Reads whatever this page and the footer of a card show.
    fn look_at_providers(&mut self, ctx: &Context) {
        if self.capture.is_some() || cfg!(test) {
            return;
        }
        self.look_for_clients(ctx);
        self.ask_plans(ctx);
    }
    /// Looks for the providers' apps once, so a guide can say what is missing.
    pub(in crate::studio) fn look_for_clients(&self, ctx: &Context) {
        if self.capture.is_some() || cfg!(test) {
            return;
        }
        if self.updates.client(Provider::OpenAI) == ClientUpdate::Unknown {
            self.updates.read_clients(ctx);
        }
    }
    /// Reads each connected plan, at most every few minutes.
    pub(crate) fn ask_plans(&mut self, ctx: &Context) {
        if self.capture.is_some() || cfg!(test) {
            return;
        }
        for p in Provider::ALL {
            // Ask only where someone is signed in and wants Vibe to look.
            if self.producer.account(p).standing == Standing::Connected {
                self.book.providers.ask(ctx, p);
            }
        }
    }
    /// The tightest limit of each plan, as last read.
    pub(crate) fn plans(&self) -> [Option<crate::panel::PlanLeft>; 3] {
        Provider::ALL.map(|p| {
            let report = self.book.providers.report(p)?;
            let limit = report
                .limits
                .iter()
                .max_by(|a, b| a.used.total_cmp(&b.used))?;
            Some(crate::panel::PlanLeft {
                name: limit.name.clone(),
                used: limit.used,
                resets: limit.resets,
            })
        })
    }
    /// Threads in any open song that a provider is answering.
    fn working_on(&self, p: Provider) -> usize {
        (0..self.project_count())
            .map(|i| self.project_at(i).1.working_on(p))
            .sum()
    }
    pub(super) fn providers_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.look_at_providers(&ctx);
        let newer: Vec<_> = Provider::ALL
            .into_iter()
            .filter(|p| self.updates.newer_client(*p).is_some())
            .collect();
        ui.horizontal(|ui| {
            ui.label(title("Providers", 15.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.ink_button("Refresh").clicked() {
                    self.book.providers.at = [None; 3];
                    self.updates.read_clients(&ctx);
                }
                let locked = newer.iter().any(|p| self.working_on(*p) > 0);
                if newer.len() > 1
                    && ui
                        .add_enabled(!locked, InkButton::new("Update all"))
                        .on_disabled_hover_text(BUSY)
                        .clicked()
                {
                    for p in &newer {
                        self.updates.update_client(&ctx, *p);
                    }
                }
            });
        });
        label(
            ui,
            "Every provider you connect works at the same time. Pick a model where you type, and give each thread its own. Vibe uses each provider’s own app and never sees your password.",
        );
        ui.add_space(4.);
        for p in Provider::ALL {
            ui.push_id(p, |ui| self.provider_card(ui, p));
            ui.add_space(4.);
        }
    }
    fn provider_card(&mut self, ui: &mut Ui, p: Provider) {
        let account = self.producer.account(p);
        let client = self.updates.client(p);
        let working = self.working_on(p);
        let locked = working > 0;
        let missing = client == ClientUpdate::Missing;
        frame(Color32::from_white_alpha(9), 13, 10)
            .corner_radius(9.)
            .stroke(Stroke::new(1_f32, Color32::from_white_alpha(20)))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8., 5.);
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(9., 20.), Sense::hover());
                    let ink = match account.standing {
                        Standing::Connected => MINT,
                        Standing::Checking => AMBER,
                        _ => Color32::from_white_alpha(60),
                    };
                    ui.painter().circle_filled(dot.center(), 4., ink);
                    ui.label(title(p.title(), 14.5));
                    if let Some(v) = client.version() {
                        ui.label(RichText::new(v).size(12.5).color(DIM));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if missing {
                            return;
                        }
                        let was =
                            matches!(account.standing, Standing::Connected | Standing::Checking);
                        let mut on = was;
                        ui.add_enabled(!locked, switch(&mut on, "", MINT))
                            .on_hover_text(if was {
                                format!("Turn off in Vibe. {} stays signed in.", short(p))
                            } else {
                                "Turn on. Signs in with the provider if you haven’t yet.".into()
                            })
                            .on_disabled_hover_text(BUSY)
                            .widget_info(|| {
                                let name = format!("Use {}", p.title());
                                WidgetInfo::selected(WidgetType::Checkbox, !locked, was, name)
                            });
                        if on && !was {
                            self.producer.sign_in(p);
                        } else if was && !on {
                            self.producer.leave(p);
                            self.book.providers.forget(p);
                        }
                        if working > 0 {
                            let s = if working == 1 { "" } else { "s" };
                            let text = format!("{working} thread{s} working");
                            ui.label(RichText::new(text).size(12.5).color(MINT));
                        }
                    });
                });
                let report = self.book.providers.report(p);
                self.provider_line(ui, p, &account, report.as_ref(), missing);
                if account.standing == Standing::Connected {
                    let asking = {
                        let plans = self.book.providers.plans.lock().unwrap();
                        match &plans[p as usize] {
                            Plan::Failed(e) => Err(e.clone()),
                            Plan::Asking(None) => Ok(true),
                            _ => Ok(false),
                        }
                    };
                    for limit in report.iter().flat_map(|r| &r.limits) {
                        limit_bar(ui, limit);
                    }
                    match asking {
                        Ok(true) => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                label(ui, "Reading your plan…");
                            });
                        }
                        Err(e) => label(ui, &format!("Limits unavailable. {e}")),
                        _ => {}
                    }
                    let today = self.spent_today(p);
                    if today.turns > 0 {
                        label(ui, &format!("Vibe today   {}", turns(today)));
                    }
                }
                ui.add_space(2.);
                let mut below = false;
                let link = |ui: &mut Ui| {
                    if let Some(url) = p.usage() {
                        ui.hyperlink_to(RichText::new("Plan and billing").size(12.5), url);
                    }
                };
                ui.horizontal(|ui| {
                    self.client_button(ui, p, locked);
                    if missing {
                        return;
                    }
                    match account.standing {
                        Standing::Connected => {
                            if self.book.providers.leaving == Some(p) {
                                if ui.ink_button("Sign out everywhere").clicked() {
                                    self.producer.sign_out(p);
                                    self.book.providers.forget(p);
                                    self.book.providers.leaving = None;
                                }
                                if ui.ink_button("Cancel").clicked() {
                                    self.book.providers.leaving = None;
                                }
                                return;
                            }
                            if ui
                                .add_enabled(!locked, InkButton::new("Sign out…"))
                                .on_disabled_hover_text(BUSY)
                                .on_hover_text(format!(
                                    "Signs {} out for every app on this computer.",
                                    short(p)
                                ))
                                .clicked()
                            {
                                self.book.providers.leaving = Some(p);
                            }
                        }
                        Standing::Checking => {
                            ui.spinner();
                            if ui.ink_button("Cancel").clicked() {
                                self.producer.leave(p);
                            }
                        }
                        Standing::SignedOut | Standing::Disconnected => {
                            if ui
                                .add_enabled(!locked, InkButton::new("Sign in"))
                                .on_disabled_hover_text(BUSY)
                                .on_hover_text("Signs in with the provider if you haven’t yet.")
                                .clicked()
                            {
                                self.producer.sign_in(p);
                            }
                        }
                    }
                    if ui.available_width() > 108. {
                        ui.with_layout(Layout::right_to_left(Align::Center), link);
                    } else {
                        below = true;
                    }
                });
                if below {
                    link(ui);
                }
            });
    }
    /// Who is signed in, or what to do about it.
    fn provider_line(
        &self,
        ui: &mut Ui,
        p: Provider,
        account: &crate::panel::Account,
        report: Option<&Report>,
        missing: bool,
    ) {
        if let Some(problem) = &account.problem {
            ui.add(Label::new(RichText::new(problem).size(12.).color(AMBER)).wrap());
            return;
        }
        if missing {
            label(ui, &format!("{} isn’t installed yet.", short(p)));
            return;
        }
        let text = match account.standing {
            Standing::Connected => {
                let plan = report
                    .and_then(|r| r.plan.as_ref())
                    .map(|n| format!("{n} plan"));
                // OpenAI's account line already names the plan.
                let who = account.identity.clone().or(plan);
                who.unwrap_or_else(|| "Signed in".into())
            }
            Standing::Checking => {
                "Checking your sign-in. Finish in the browser if it opens.".into()
            }
            Standing::SignedOut => "Signed out".into(),
            Standing::Disconnected => "Turned off in Vibe".into(),
        };
        let line = Label::new(RichText::new(&text).size(12.5).color(DIM)).truncate();
        ui.add(line).on_hover_text(text);
        if p == Provider::Google {
            // Antigravity's own terms ask people to know this before they share work with it.
            label(
                ui,
                "For adults 18 and over. On personal plans Google may review and use what you send, unless you turn that off in Antigravity.",
            );
            ui.hyperlink_to(
                RichText::new("Terms").size(12.5),
                "https://antigravity.google/terms",
            );
        } else if p == Provider::Claude {
            label(
                ui,
                "Works from measurements. It cannot listen to your song.",
            );
        }
    }
    /// Install, update or say that nothing is newer.
    fn client_button(&mut self, ui: &mut Ui, p: Provider, locked: bool) {
        let ctx = ui.ctx().clone();
        let state = self.updates.client(p);
        let quiet = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).size(12.5).color(MINT));
        };
        let label = match &state {
            ClientUpdate::Unknown => {
                ui.spinner();
                return;
            }
            ClientUpdate::Missing => {
                ui.hyperlink_to(format!("Get {}", short(p)), p.install());
                return;
            }
            ClientUpdate::Updating(_) => {
                ui.spinner();
                ui.label(RichText::new("Updating…").size(12.5).color(DIM));
                return;
            }
            ClientUpdate::Updated { version, changed } => {
                let done = format!("Updated to {version}");
                quiet(ui, if *changed { &done } else { "Up to date" });
                return;
            }
            ClientUpdate::Installed { latest, .. } => {
                match (self.updates.newer_client(p), latest) {
                    (Some(newer), _) => format!("Update to {newer}"),
                    (None, Some(_)) => {
                        quiet(ui, "Up to date");
                        return;
                    }
                    (None, None) => "Check for update".into(),
                }
            }
            ClientUpdate::Failed(_) => "Try the update again".into(),
        };
        if ui
            .add_enabled(!locked, InkButton::new(label).leading(Icon::Update, MINT))
            .on_disabled_hover_text(BUSY)
            .clicked()
        {
            self.updates.update_client(&ctx, p);
        }
        if let ClientUpdate::Failed(error) = state {
            ui.add(Label::new(RichText::new(&error).size(12.).color(AMBER)).truncate())
                .on_hover_text(error);
        }
    }
}
const BUSY: &str = "Producer is working. Try again when it finishes.";

#[test]
fn numbers_stay_short() {
    let all = [0, 999, 1_234, 45_678, 999_499, 2_345_678, 7_100_000_000];
    let text: Vec<_> = all.into_iter().map(count).collect();
    assert_eq!(text, ["0", "999", "1.2K", "46K", "999K", "2.3M", "7.1B"]);
}
