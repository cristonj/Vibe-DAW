//! What the guide says: the tour's card, the welcome, the question for someone
//! who is busy, and a line about what just happened.
use super::tour::Extra;
use super::*;
use crate::panel::Standing;
use crate::providers::Provider;
use crate::updates::ClientUpdate;

const WIDTH: f32 = 316.;
const GAP: f32 = 14.;

fn body(ui: &mut Ui, words: &str) -> Response {
    let r = ui.add(Label::new(RichText::new(words).size(14.).color(FG)).wrap());
    // Screen readers say each step as it arrives.
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_live(accesskit::Live::Polite));
    r
}
/// A surface over everything, which never takes the keyboard by itself.
fn card(ctx: &Context, id: &str, at: Pos2, width: f32, content: impl FnOnce(&mut Ui)) -> Rect {
    let area = Area::new(Id::new(id))
        .order(Order::Tooltip)
        .fixed_pos(at)
        .constrain(true)
        .fade_in(ctx.style().animation_time > 0.);
    let shown = area.show(ctx, |ui| {
        Frame::window(&ctx.style())
            .fill(FLOATING)
            .corner_radius(12.)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(width - 28.);
                ui.spacing_mut().item_spacing = vec2(6., 8.);
                content(ui);
            });
    });
    shown.response.rect
}
/// The size a card had, so the next frame can place it well.
fn last_size(ctx: &Context, id: &str, or: Vec2) -> Vec2 {
    ctx.memory(|m| m.area_rect(Id::new(id)))
        .map_or(or, |r| r.size())
}

/// Beside the targets if there is room, else where it covers the least.
fn beside(screen: Rect, targets: &[Rect], size: Vec2) -> Pos2 {
    let safe = screen.shrink(12.);
    let fit = |at: Pos2| {
        let x =
            at.x.clamp(safe.left(), (safe.right() - size.x).max(safe.left()));
        let y =
            at.y.clamp(safe.top(), (safe.bottom() - size.y).max(safe.top()));
        pos2(x, y)
    };
    let Some(first) = targets.first() else {
        return fit(safe.center_bottom() - vec2(size.x / 2., size.y + 34.));
    };
    let all = targets.iter().fold(*first, |a, r| a.union(*r));
    let mid = all.center() - size / 2.;
    let spots = [
        pos2(mid.x, all.bottom() + GAP),
        pos2(mid.x, all.top() - GAP - size.y),
        pos2(all.left() - GAP - size.x, mid.y),
        pos2(all.right() + GAP, mid.y),
        // A target as large as the window has the card inside, low and centered.
        pos2(mid.x, all.bottom() - GAP - size.y),
        safe.right_bottom() - size,
        safe.left_bottom() - vec2(0., size.y),
        safe.right_top() - vec2(size.x, 0.),
    ];
    let hides = |at: Pos2| {
        let r = Rect::from_min_size(at, size).expand(4.);
        targets
            .iter()
            .map(|t| {
                let over = t.intersect(r);
                if over.is_positive() { over.area() } else { 0. }
            })
            .sum::<f32>()
    };
    let mut best = fit(spots[0]);
    for at in spots.map(fit) {
        if hides(at) + 1. < hides(best) {
            best = at;
        }
    }
    best
}

impl Guide {
    pub(super) fn last_card(&self) -> Pos2 {
        self.card_mid.unwrap_or_default()
    }
}

impl Studio {
    pub(super) fn guide_cards(&mut self, ctx: &Context) {
        // A question on screen comes first.
        if self.error.is_some() || self.question.is_some() || self.pending.is_some() {
            return;
        }
        if self.guide.welcome {
            self.welcome_card(ctx);
        } else if self.guide.tour.is_some() {
            self.tour_card(ctx);
        }
        self.ask_card(ctx);
        self.note_card(ctx);
    }

    fn welcome_card(&mut self, ctx: &Context) {
        let screen = ctx.screen_rect();
        let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("guide light")));
        dim_around(&p, screen, &[], 0.45);
        let width = 372_f32.min(screen.width() - 24.);
        let size = last_size(ctx, "welcome", vec2(width, 190.));
        let mut choice = None;
        let demo = self.project.name == Project::demo().name;
        let open = if demo { "A demo song is open. " } else { "" };
        let words = format!(
            "{open}Take a two-minute look around and connect the AI app Producer works with, or go straight to making music."
        );
        let r = card(ctx, "welcome", screen.center() - size / 2., width, |ui| {
            ui.horizontal(|ui| {
                ui.label(title("Welcome to Vibe", 19.));
                trailing(ui, |ui| {
                    if tool(ui, Icon::Close, "Skip the tour").clicked() {
                        choice = Some(false);
                    }
                });
            });
            body(ui, &words);
            ui.add_space(4.);
            ui.horizontal(|ui| {
                if primary(ui, "Show me around").clicked() {
                    choice = Some(true);
                }
                if ui.ink_button("Skip").clicked() {
                    choice = Some(false);
                }
            });
            label(ui, "The tour is also in Settings · Updates & about.");
        });
        outline(&p, r.expand(1.), 12., 1., 1., 1.);
        self.guide.cards.push(r);
        match choice {
            Some(true) => self.start_intro(ctx),
            Some(false) => self.leave_welcome(),
            None => {}
        }
    }

    fn tour_card(&mut self, ctx: &Context) {
        let Some(walk) = &self.guide.tour else { return };
        let extra = walk.extra();
        let (at, steps) = (walk.at, walk.route.steps.len());
        let (last, intro) = (walk.last(), walk.intro);
        let words = walk.step().text.clone();
        let waits = !matches!(walk.step().done, Done::Next) && walk.done.is_none();
        let name = walk.route.name.clone();
        let finishing = walk.done.is_some() || walk.showing.is_some();
        let now = self.guide.now;
        let away = !finishing
            && self.guide.going.is_none()
            && match &self.guide.lit {
                Some(lit) => lit.lost.is_some_and(|since| now - since > 0.8),
                None => now - walk.since > PATIENCE + 0.5,
            };
        let show = !finishing && !away && self.can_show();
        let saved = !intro && last && self.tour_saved();
        let screen = ctx.screen_rect();
        let width = if extra == Some(Extra::Providers) {
            372.
        } else {
            WIDTH
        };
        let width = f32::min(width, screen.width() - 24.);
        let size = last_size(ctx, "tour", vec2(width, 130.));
        let targets: Vec<_> = self
            .guide
            .lit
            .iter()
            .flat_map(|l| l.targets.iter().filter_map(|t| t.rect))
            .collect();
        let waiting = targets.is_empty() && self.guide.going.is_some();
        let to = match self.guide.card_at {
            // Between two steps it stays until the next target is found.
            Some(at) if waiting => at,
            _ => beside(screen, &targets, vec2(width, size.y)),
        };
        let motion = ctx.style().animation_time > 0.;
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let place = match self.guide.card_at {
            Some(from) if motion && (to - from).length() > 0.5 => {
                ctx.request_repaint();
                from + (to - from) * (1. - (-dt * 15.).exp())
            }
            _ => to,
        };
        self.guide.card_at = Some(place);

        enum Press {
            Back,
            Next,
            Skip,
            Show,
            Return,
            Keep,
            New,
        }
        let mut press = None;
        let r = card(ctx, "tour", place, width, |ui| {
            ui.horizontal(|ui| {
                label(ui, &format!("{name}  ·  {} of {steps}", at + 1));
                trailing(ui, |ui| {
                    if tool(ui, Icon::Close, "Leave the tour").clicked() {
                        press = Some(Press::Skip);
                    }
                });
            });
            body(ui, &words);
            if extra == Some(Extra::Providers) {
                self.provider_rows(ui);
            }
            if away {
                label(ui, "That moved out of view.");
            }
            // How far along, as one thin line in the logo's colors.
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.), Sense::hover());
            let p = ui.painter();
            p.rect_filled(bar, 1.5, Color32::from_white_alpha(22));
            let part = (at + 1) as f32 / steps as f32;
            let done = bar.with_max_x(bar.left() + bar.width() * part);
            brand_face(p, Id::new("tour progress"), done, 1.5, true, 0.1);
            ui.horizontal(|ui| {
                if !last {
                    // Plain words line up with the text above them.
                    let skip = ui.scope(|ui| {
                        ui.spacing_mut().button_padding.x = 0.;
                        quiet(ui, "Skip tour").clicked()
                    });
                    if skip.inner {
                        press = Some(Press::Skip);
                    }
                }
                if last && !intro {
                    let name = if saved { "Saved" } else { "Save tour" };
                    let hint = "Run it again from Find any action";
                    if ui
                        .add(InkButton::selectable(saved, name))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        press = Some(Press::Keep);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if away {
                        if primary(ui, "Take me back").clicked() {
                            press = Some(Press::Return);
                        }
                    } else {
                        let next = if last { "Done" } else { "Next" };
                        // While a step waits for its doing, that is the main thing.
                        let hit = if waits {
                            ui.ink_button(next)
                        } else {
                            primary(ui, next)
                        };
                        if hit.clicked() {
                            press = Some(Press::Next);
                        }
                        if show && ui.ink_button("Show me").clicked() {
                            press = Some(Press::Show);
                        }
                    }
                    if extra == Some(Extra::Finish) && ui.ink_button("New song").clicked() {
                        press = Some(Press::New);
                    }
                    if at > 0 && ui.ink_button("Back").clicked() {
                        press = Some(Press::Back);
                    }
                });
            });
        });
        self.guide.card_mid = Some(r.center());
        self.guide.cards.push(r);
        match press {
            Some(Press::Back) => self.tour_back(ctx),
            Some(Press::Next) => self.tour_next(ctx),
            Some(Press::Skip) => self.end_tour(false),
            Some(Press::Show) => self.begin_show(),
            Some(Press::Return) => self.tour_return(ctx),
            Some(Press::Keep) => self.keep_tour(),
            Some(Press::New) => {
                self.end_tour(true);
                self.queue(Action::New);
            }
            None => {}
        }
    }

    /// Everything needed to connect Producer, without leaving the tour.
    fn provider_rows(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.look_for_clients(&ctx);
        for p in Provider::ALL {
            let account = self.producer.account(p);
            let missing = self.updates.client(p) == ClientUpdate::Missing;
            let (company, app) = p.title().split_once(" · ").unwrap_or(("", p.title()));
            let note = match account.standing {
                Standing::Connected => account.identity.clone().unwrap_or("Ready".into()),
                Standing::Checking => "Finish in your web browser".into(),
                _ if missing => format!("{company} · Not installed"),
                _ => company.into(),
            };
            ui.push_id(p as usize, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.label(title(app, 14.));
                        label(ui, &note);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        match account.standing {
                            Standing::Connected => {
                                let (r, _) = ui.allocate_exact_size(vec2(22., 22.), Sense::hover());
                                icon(ui.painter(), r.center(), Icon::Check, MINT);
                            }
                            Standing::Checking => {
                                if ui.ink_button("Cancel").clicked() {
                                    self.producer.leave(p);
                                }
                                ui.spinner();
                            }
                            _ if missing => {
                                if ui.ink_button("Get it").on_hover_text(p.install()).clicked() {
                                    ctx.open_url(OpenUrl::new_tab(p.install()));
                                }
                                if ui.ink_button("Check again").clicked() {
                                    self.updates.read_clients(&ctx);
                                }
                            }
                            _ => {
                                if ui.ink_button("Sign in").clicked() {
                                    self.producer.sign_in(p);
                                }
                            }
                        }
                    });
                });
                if let Some(problem) = account.problem.filter(|_| !missing) {
                    ui.add(Label::new(RichText::new(problem).size(12.).color(AMBER)).wrap());
                }
            });
        }
        label(ui, "You can do this later in Settings · Providers.");
    }

    /// Asks someone who is working before the screen moves. It never takes the
    /// keyboard, so a key meant for something else can't answer it.
    fn ask_card(&mut self, ctx: &Context) {
        let Some(asking) = &self.guide.asking else {
            return;
        };
        // Producer has gone on in words by now. The chat keeps the button.
        if self.guide.now - asking.since > 24. {
            self.not_now();
            return;
        }
        let verb = match asking.what {
            Request::Show(_) => "show you",
            Request::Tour(_) => "start a tour",
        };
        let what = asking.what.title().to_owned();
        let mut choice = None;
        let r = self.edge_card(ctx, "guide asks", |ui| {
            label(ui, &format!("Producer wants to {verb}"));
            ui.label(title(&what, 14.));
            if ui.ink_button("Show me").clicked() {
                choice = Some(true);
            }
            if quiet(ui, "Not now").clicked() {
                choice = Some(false);
            }
        });
        self.guide.cards.push(r);
        ctx.request_repaint_after(Duration::from_millis(250));
        match choice {
            Some(true) => {
                if let Some(a) = self.guide.asking.take() {
                    self.guide_to(ctx, a.what, a.reply);
                }
            }
            Some(false) => self.not_now(),
            None => {}
        }
    }
    fn note_card(&mut self, ctx: &Context) {
        let g = &self.guide;
        let Some(note) = &g.note else { return };
        if g.asking.is_some() || g.welcome {
            return;
        }
        if g.now - note.since > NOTE {
            self.guide.note = None;
            return;
        }
        let (words, back) = (note.text.clone(), note.back.is_some());
        let mut go_back = false;
        let r = self.edge_card(ctx, "guide note", |ui| {
            body(ui, &words);
            if back
                && ui
                    .ink_button("Back")
                    .on_hover_text("Back to where you were")
                    .clicked()
            {
                go_back = true;
            }
        });
        self.guide.cards.push(r);
        ctx.request_repaint_after(Duration::from_millis(250));
        if go_back && let Some(view) = self.guide.note.take().and_then(|n| n.back) {
            self.guide.dark();
            self.go_back(ctx, &view);
        }
    }
    /// One row at the foot of the window, off the controls in the footer.
    fn edge_card(&self, ctx: &Context, id: &str, content: impl FnOnce(&mut Ui)) -> Rect {
        let screen = ctx.screen_rect();
        let size = last_size(ctx, id, vec2(330., 48.));
        let at = pos2(
            screen.center().x - size.x / 2.,
            screen.bottom() - size.y - 40.,
        );
        let area = Area::new(Id::new(id))
            .order(Order::Tooltip)
            .fixed_pos(at)
            .constrain(true)
            .fade_in(ctx.style().animation_time > 0.);
        let shown = area.show(ctx, |ui| {
            Frame::window(&ctx.style())
                .fill(FLOATING)
                .corner_radius(10.)
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_max_width((screen.width() - 60.).min(620.));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        content(ui);
                    });
                });
        });
        shown.response.rect
    }
}
fn quiet(ui: &mut Ui, name: &str) -> Response {
    ui.add(InkButton::new(RichText::new(name).color(DIM)).frame_when_inactive(false))
}

#[test]
fn a_card_stays_off_what_it_explains() {
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.));
    let size = vec2(316., 140.);
    let boxed = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pos2(x, y), vec2(w, h));
    for target in [
        boxed(480., 12., 40., 34.),
        boxed(900., 640., 90., 30.),
        boxed(700., 60., 300., 600.),
        boxed(0., 400., 1000., 280.),
        boxed(0., 60., 300., 600.),
    ] {
        let at = Rect::from_min_size(beside(screen, &[target], size), size);
        assert!(screen.contains_rect(at), "{target:?}");
        assert!(!at.intersects(target), "{target:?}");
    }
    // Nothing is beside a target as large as the window.
    let at = beside(screen, &[screen], size);
    assert!(screen.contains_rect(Rect::from_min_size(at, size)));
}
