//! Takes people places and points at things there, for Producer, tours and Find
//! any action. None of it is a song edit, and any click or key is in charge.
use super::*;
use crate::producer::places::{Done, Guide as Request, Move, On, Place, Route, Step, Tour};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Instant;

mod card;
mod find;
#[cfg(test)]
pub(super) use find::Is;
mod motion;
mod tour;
mod views;
pub(crate) use motion::{Glide, NoteGlide};
use tour::Walk;
use views::View;
pub(crate) use views::place_of;

/// Someone who used Vibe this recently is asked before the screen moves.
const BUSY: f32 = 4.;
/// How long a move may look for its target, in seconds.
const PATIENCE: f64 = 1.6;
/// How long a highlight without a tour stays.
const STAY: f64 = 20.;
const NOTE: f64 = 7.;
/// How long someone busy has to choose, in seconds. A little less than Producer waits.
const CHOOSE: f64 = 8.;

/// Parts of the song on screen, by identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Spot {
    Track(u64),
    Strip(u64),
    Clip(u64),
    Note(u64, u8, u32),
}
/// What to show, who waits for it and when its message was sent.
type Call = ((Request, Reply), Option<Instant>);
type Reply = mpsc::Sender<std::result::Result<String, String>>;

/// A move on its way.
struct Going {
    go: Move,
    since: f64,
    aimed: bool,
    /// Where it left from, unless a tour is running.
    back: Option<Box<View>>,
    reply: Option<Reply>,
    /// Frames until the next attempt to bring the target into view.
    wait: u8,
}
struct Target {
    on: On,
    label: String,
    id: Option<Id>,
    rect: Option<Rect>,
    was: Option<String>,
    /// The side its label is on, chosen once so that it stays put.
    side: Option<usize>,
}
/// Lights on their targets.
struct Lit {
    /// Where it was looked for. A track is in the arrangement and in the mixer.
    place: Place,
    targets: Vec<Target>,
    since: f64,
    from: Pos2,
    /// Out of view since then.
    lost: Option<f64>,
}
struct Asking {
    what: Request,
    reply: Option<Reply>,
    since: f64,
}
struct Said {
    text: String,
    since: f64,
    back: Option<Box<View>>,
}
#[derive(Default)]
pub(crate) struct Guide {
    spots: RefCell<HashMap<Spot, Rect>>,
    areas: HashMap<Place, Rect>,
    ruler: Option<(f32, f32, Rect)>,
    /// The beats the arrangement shows.
    pub(super) in_view: Option<(f32, f32)>,
    top: f32,
    pub(super) glide: Option<Glide>,
    pub(super) notes: Option<NoteGlide>,
    strip: Option<u64>,
    now: f64,
    touched: Option<Instant>,
    going: Option<Going>,
    lit: Option<Lit>,
    leaving: Option<(Vec<Rect>, f64)>,
    asking: Option<Asking>,
    /// What was asked for and not shown, for the button in the chat.
    offer: Option<Request>,
    note: Option<Said>,
    tour: Option<Walk>,
    pub(super) welcome: bool,
    /// When a picture of the guide was asked for.
    pictured: Option<f64>,
    /// The cards on screen, which are not part of what they explain.
    cards: Vec<Rect>,
    card_at: Option<Pos2>,
    ticks: Vec<(Pos2, f32, f64)>,
    requests: Vec<(Id, accesskit::Action)>,
    queued: Option<Request>,
    /// Asked for while the pointer was down. It goes when the pointer lets go.
    held: Option<Call>,
    #[cfg(test)]
    tested: Option<Call>,
    saved: Option<Vec<Tour>>,
    card_mid: Option<Pos2>,
    /// The song after a step that Show me did, for the next frame.
    practiced: Option<Project>,
}

impl Guide {
    fn watching(&self) -> bool {
        self.going.is_some() || self.lit.is_some() || self.tour.is_some()
    }
    /// Remembers where a part of the song is while something points at it.
    /// Enough of it has to show. A long clip fills the view without its ends.
    pub(crate) fn spot(&self, spot: Spot, rect: Rect, view: Rect) {
        let seen = rect.intersect(view);
        let most = rect.size().min(view.size());
        if self.watching() && seen.is_positive() && seen.area() >= 0.45 * most.x * most.y {
            self.spots.borrow_mut().insert(spot, seen);
        }
    }
    pub(crate) fn area(&mut self, place: Place, rect: Rect) {
        self.areas.insert(place, rect);
    }
    pub(crate) fn ruler(&mut self, zero: f32, ppb: f32, seen: Rect) {
        self.ruler = Some((zero, ppb, seen));
    }
    pub(crate) fn timeline(&mut self, offset: f32, room: f32, ppb: f32) {
        self.in_view = Some((offset / ppb, (offset + room) / ppb));
    }
    /// The mixer strip to scroll to, once.
    pub(crate) fn strip_wanted(&mut self, mut strips: impl Iterator<Item = u64>) -> Option<usize> {
        let id = self.strip.take()?;
        strips.position(|s| s == id)
    }
    /// Uses a control as a click would, on the next frame.
    fn press(&mut self, id: Id) {
        self.requests.push((id, accesskit::Action::Click));
    }
    /// Something to show that did not come through a running reply.
    pub(super) fn ask(&mut self, what: Request) {
        self.queued = Some(what);
    }
    /// What Producer wanted to show and still can.
    pub(crate) fn offered(&self) -> Option<&str> {
        self.offer.as_ref().map(Request::title)
    }
    /// Hands this frame's own clicks and scrolls to the window.
    pub(crate) fn send(&mut self, raw: &mut RawInput) {
        for (id, action) in self.requests.drain(..) {
            raw.events
                .push(Event::AccessKitActionRequest(accesskit::ActionRequest {
                    action,
                    target: id.value().into(),
                    data: None,
                }));
        }
    }
    fn say(&mut self, text: String, back: Option<Box<View>>) {
        self.note = Some(Said {
            text,
            since: self.now,
            back,
        });
    }
    fn dark(&mut self) {
        if let Some(lit) = self.lit.take() {
            let rects = lit.targets.iter().filter_map(|t| t.rect).collect();
            self.leaving = Some((rects, self.now));
        }
    }
    /// Forgets everything that belonged to a song that was put away.
    pub(super) fn clear(&mut self) {
        let keep = (self.saved.take(), self.welcome);
        *self = Self::default();
        (self.saved, self.welcome) = keep;
    }
}

/// A press, a key or the wheel. The pointer passing by says nothing.
fn by_hand(e: &Event) -> bool {
    match e {
        Event::PointerButton { .. } | Event::MouseWheel { .. } | Event::Zoom(_) => true,
        Event::Key { pressed, .. } => *pressed,
        Event::Text(_) | Event::Paste(_) | Event::Cut => true,
        _ => false,
    }
}

impl Studio {
    /// Before the frame is drawn: input, new requests and the next move.
    pub(super) fn guide_start(&mut self, ctx: &Context) {
        let g = &mut self.guide;
        g.now = ctx.input(|i| i.time);
        g.spots.get_mut().clear();
        g.areas.clear();
        g.ruler = None;
        let cards = std::mem::take(&mut g.cards);
        let (hand, press, typed) = ctx.input(|i| {
            let at = i.pointer.interact_pos();
            let on_card = at.is_some_and(|at| cards.iter().any(|c| c.contains(at)));
            let pressed = |e: &Event| matches!(e, Event::PointerButton { pressed: true, .. });
            let key = |e: &Event| matches!(e, Event::Key { pressed: true, .. });
            (
                i.events.iter().any(by_hand) && !on_card,
                i.events.iter().any(pressed) && !on_card,
                i.events.iter().any(key),
            )
        });
        if hand {
            g.touched = Some(Instant::now());
            // Whoever is at the controls decides where to look.
            if g.glide.take().is_some() | g.notes.take().is_some() {
                g.strip = None;
            }
        }
        if (press || typed) && g.tour.is_none() && g.lit.is_some() {
            g.dark();
        }
        if g.welcome && press {
            self.leave_welcome();
        }
        if let Some(song) = self.guide.practiced.take() {
            self.project = song;
        }
        self.guide_keys(ctx);
        self.take_requests(ctx);
    }
    fn guide_keys(&mut self, ctx: &Context) {
        let g = &self.guide;
        let busy = ctx.wants_keyboard_input() || Popup::is_any_open(ctx);
        let active = g.tour.is_some() || g.welcome || g.lit.is_some() || g.asking.is_some();
        if !active || busy || self.error.is_some() || self.question.is_some() {
            return;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::Escape) {
            if self.guide.asking.is_some() {
                self.not_now();
            } else if self.guide.welcome {
                self.leave_welcome();
            } else if self.guide.tour.is_some() {
                self.end_tour(false);
            } else {
                self.guide.dark();
            }
            return;
        }
        // Enter goes on only when nothing else could want it.
        let free = ctx.memory(|m| m.focused()).is_none();
        let reading = |w: &Walk| matches!(w.step().done, Done::Next);
        if free && (self.guide.welcome || self.guide.tour.as_ref().is_some_and(reading)) {
            let other = self.settings_open || self.palette.open || self.projects.open;
            if !other && key(Key::Enter) {
                if self.guide.welcome {
                    self.start_intro(ctx);
                } else {
                    self.tour_next(ctx);
                }
            }
        }
    }

    /// Someone in the middle of something, who should be asked first. Whoever
    /// asked to be shown is waiting for it, wherever the pointer went since.
    fn occupied(&self, ctx: &Context, asked: Option<Instant>, wanted: bool) -> bool {
        let recent = self.guide.touched.is_some_and(|at| {
            at.elapsed().as_secs_f32() < BUSY
                && asked.is_none_or(|sent| at > sent + Duration::from_millis(400))
        });
        // The message box keeps the keyboard after sending. That is not work.
        let panel = self.guide.areas.get(&Place::Producer).copied();
        let typing = typing::field(ctx).is_some_and(|id| {
            let field = ctx.read_response(id);
            !field.is_some_and(|f| panel.is_some_and(|p| p.contains(f.rect.center())))
        });
        if wanted {
            return typing || self.waiting();
        }
        recent || typing || ctx.input(|i| i.pointer.any_down()) || self.stuck(ctx)
    }
    /// Something is open that a move must not take away.
    fn stuck(&self, ctx: &Context) -> bool {
        self.waiting() || Popup::is_any_open(ctx)
    }
    /// A recording, or something that needs an answer first.
    fn waiting(&self) -> bool {
        self.recording.open
            || self.error.is_some()
            || self.question.is_some()
            || self.pending.is_some()
            || self.file_job.is_some()
    }
    fn take_requests(&mut self, ctx: &Context) {
        let call = self.producer.take_guide();
        #[cfg(test)]
        let call = call.or_else(|| self.guide.tested.take());
        if call.is_some() {
            self.guide.held = call;
        }
        let queued = self.guide.queued.take();
        let (what, reply, asked) = match (self.guide.held.take(), queued) {
            (Some(((what, reply), asked)), _) => {
                // Nothing jumps away from under a drag.
                if what.asked() && ctx.input(|i| i.pointer.any_down()) {
                    self.guide.held = Some(((what, reply), asked));
                    ctx.request_repaint();
                    return;
                }
                (what, Some(reply), asked)
            }
            (None, Some(what)) => (what, None, None),
            (None, None) => return,
        };
        self.guide.offer = None;
        let always = !self.producer.studio_prefs().guide;
        // Someone on a tour is already following along.
        if always || self.occupied(ctx, asked, what.asked()) {
            // One prompt, for the latest place.
            self.guide.asking = Some(Asking {
                what,
                reply,
                since: self.guide.now,
            });
        } else {
            self.guide.asking = None;
            self.guide_to(ctx, what, reply);
        }
        ctx.request_repaint();
    }
    fn not_now(&mut self) {
        self.explain("The musician chose Not now, so nothing moved.");
    }
    /// Lets Producer go on in words. The chat keeps a button for the rest.
    fn explain(&mut self, why: &str) {
        let Some(asking) = self.guide.asking.take() else {
            return;
        };
        if let Some(reply) = asking.reply {
            let said =
                format!("{why} Explain in words instead. A Show me button stays in the chat.");
            let _ = reply.send(Ok(said));
        }
        self.guide.offer = Some(asking.what);
    }
    /// What the button in the chat does.
    pub(crate) fn show_offer(&mut self, ctx: &Context) {
        if let Some(what) = self.guide.offer.take() {
            self.guide_to(ctx, what, None);
        }
    }
    fn guide_to(&mut self, ctx: &Context, what: Request, reply: Option<Reply>) {
        match what {
            Request::Show(go) => {
                if self.guide.tour.is_some() {
                    self.end_tour(false);
                }
                self.start_move(ctx, go, reply);
            }
            Request::Tour(route) => {
                let steps = route.steps.len();
                let name = route.name.clone();
                self.start_tour(ctx, Walk::new(*route));
                if let Some(reply) = reply {
                    let said = format!(
                        "The tour “{name}” is on screen with {steps} steps. Vibe runs it from here, so don’t repeat the steps."
                    );
                    let _ = reply.send(Ok(said));
                }
            }
        }
    }
    /// Goes somewhere now. Nothing is lit until it is in view.
    pub(super) fn start_move(&mut self, ctx: &Context, go: Move, reply: Option<Reply>) {
        ctx.enable_accesskit();
        let back = self.guide.tour.is_none().then(|| Box::new(self.view(ctx)));
        self.guide.dark();
        self.guide.note = None;
        self.guide.going = Some(Going {
            go,
            since: self.guide.now,
            aimed: false,
            back,
            reply,
            wait: 0,
        });
        ctx.request_repaint();
    }

    /// After the frame is drawn, when everything has a place on screen.
    pub(super) fn guide_finish(&mut self, ctx: &Context) {
        self.follow_move(ctx);
        self.follow_lights(ctx);
        self.follow_tour(ctx);
        self.paint_guide(ctx);
        self.guide_cards(ctx);
    }
    fn follow_move(&mut self, ctx: &Context) {
        let Some(mut going) = self.guide.going.take() else {
            return;
        };
        ctx.request_repaint();
        let now = self.guide.now;
        let late = now - going.since > PATIENCE;
        let place = going.go.place.unwrap_or(Place::TopBar);
        if !going.aimed {
            // Producer's last edits may still be on their way into the song.
            let result = self.open_first(ctx, &going.go, place);
            match result {
                Ok(()) => going.aimed = true,
                Err(why) if late => return self.lose(ctx, going, why),
                Err(_) => {}
            }
            self.guide.going = Some(going);
            return;
        }
        let mut missing = None;
        let mut targets = vec![];
        let ready = self.place_open(ctx, place) || place.window();
        for (on, label) in &going.go.lights {
            let found = if ready {
                self.locate(ctx, on, place)
            } else {
                None
            };
            match found {
                Some((id, rect, true)) => targets.push(Target {
                    on: on.clone(),
                    label: label.clone(),
                    id,
                    rect: Some(rect),
                    was: id.and_then(|id| find::value(ctx, id)),
                    side: None,
                }),
                // It is there, but scrolled away.
                Some((Some(id), _, false)) if going.wait == 0 => {
                    let act = accesskit::Action::ScrollIntoView;
                    self.guide.requests.push((id, act));
                    missing = Some(on.clone());
                }
                None if matches!(on, On::Place(_)) && ready => {}
                _ => missing = Some(on.clone()),
            }
        }
        let gliding = self.guide.glide.is_some() || self.guide.notes.is_some();
        if missing.is_some() && !late || !ready && !late || gliding && !late && targets.is_empty() {
            if going.wait == 0 {
                // Menus take a click, and a strip out of view is not drawn yet.
                if !ready {
                    let _ = self.open_place(ctx, place, self.track);
                }
                self.guide.strip = self.guide.strip.or(going.go.track);
                going.wait = 5;
            }
            going.wait -= 1;
            self.guide.going = Some(going);
            return;
        }
        if !ready {
            let why = format!("Could not open {}", place.said());
            return self.lose(ctx, going, why);
        }
        // A tour still says where to look when its control hides in a small window.
        if targets.is_empty()
            && self.guide.tour.is_some()
            && let Some(On::Control(name, _, home)) = &missing
        {
            let home = home.unwrap_or(place);
            // The top bar moves what does not fit into File.
            let file = On::Control("File".into(), None, Some(home));
            let file = (home == Place::TopBar).then_some(file);
            // And the editor's tabs become one menu, named after the open one.
            let tab = Place::named(name).and_then(views::dock).is_some();
            let open = place_of(self.dock).title().to_owned();
            let tabs = tab.then_some(On::Control(open, None, Some(home)));
            for on in file.into_iter().chain(tabs).chain([On::Place(home)]) {
                if let Some((id, rect, true)) = self.locate(ctx, &on, place) {
                    targets.push(Target {
                        on,
                        label: String::new(),
                        id,
                        rect: Some(rect),
                        was: None,
                        side: None,
                    });
                    break;
                }
            }
        }
        if targets.is_empty() && missing.is_some() {
            // Some controls move into a menu when the window is small.
            let what = match missing {
                Some(On::Control(name, ..)) => format!(
                    "{name} is not on screen now. It may need something selected, or a larger window"
                ),
                _ => "That part of the song is not in view".into(),
            };
            return self.lose(ctx, going, what);
        }
        let title = going.go.title.clone();
        let told = missing.is_none();
        if let Some(reply) = going.reply {
            let more = if told {
                ""
            } else {
                " Part of it could not be shown."
            };
            let _ = reply.send(Ok(format!("Showing {title}.{more}")));
        }
        if self.guide.tour.is_none() {
            self.guide.say(format!("Showing {title}"), going.back);
        }
        let from = self.light_from(ctx);
        if !targets.is_empty() {
            self.guide.lit = Some(Lit {
                place,
                targets,
                since: now,
                from,
                lost: None,
            });
        }
    }
    fn open_first(
        &mut self,
        ctx: &Context,
        go: &Move,
        place: Place,
    ) -> std::result::Result<(), String> {
        if self.stuck(ctx) && !(self.recording.open && place == Place::RecordAudio) {
            if Popup::is_any_open(ctx) {
                Popup::close_all(ctx);
            } else {
                return Err("Vibe is waiting for an answer on screen".into());
            }
        }
        let known = |id: &u64| self.project.tracks.iter().position(|t| t.id.0 == *id);
        let track = match &go.track {
            Some(id) => known(id).ok_or("That track is no longer in the song")?,
            None => self.track,
        };
        // Select before opening, so an editor opens on the right thing.
        self.aim(go)?;
        self.open_place(ctx, place, track)
    }
    fn lose(&mut self, ctx: &Context, going: Going, why: String) {
        if let Some(reply) = going.reply {
            let _ = reply.send(Err(why.clone()));
        } else if self.guide.tour.is_none() {
            self.guide.say(why, None);
        }
        // Nothing half open is left behind.
        if let Some(back) = going.back {
            self.go_back(ctx, &back);
        }
    }
    /// The logo, or where the light already is.
    fn light_from(&self, ctx: &Context) -> Pos2 {
        let last = self.guide.leaving.as_ref();
        let last = last.and_then(|(rects, at)| {
            (self.guide.now - at < 1.5).then(|| rects.first().map(Rect::center))?
        });
        last.unwrap_or_else(|| ctx.screen_rect().min + vec2(52., 30.))
    }

    /// Where a target is, and whether enough of it shows.
    fn locate(&self, ctx: &Context, on: &On, place: Place) -> Option<(Option<Id>, Rect, bool)> {
        let g = &self.guide;
        let spot = |s| g.spots.borrow().get(&s).map(|r| (None, *r, true));
        match on {
            On::Control(name, owner, home) => {
                let own = owner.or_else(|| self.project.tracks.get(self.track).map(|t| t.id.0));
                let own = own.and_then(|id| self.project.tracks.iter().find(|t| t.id.0 == id));
                let own = own.map(|t| t.name.as_str());
                let home = home.unwrap_or(place);
                let over = home.window() || home.menu();
                let area = g.areas.get(&home).copied();
                let here = |r: &Response| {
                    if over {
                        r.layer_id.order != Order::Background
                    } else {
                        r.layer_id.order == Order::Background
                            && area.is_none_or(|a| a.expand(2.).contains(r.rect.center()))
                    }
                };
                let r = find::best(ctx, name, own, here).or_else(|| {
                    let track = owner.and(own);
                    // Drawn somewhere else than the list says is still the control.
                    find::best(ctx, name, track, |r| {
                        r.layer_id.order == Order::Background || over
                    })
                })?;
                let seen = find::in_view(&r);
                Some((Some(r.id), r.interact_rect.intersect(r.rect), seen))
            }
            On::Place(p) => {
                let r = g.areas.get(p)?;
                Some((None, r.shrink(5.), true))
            }
            On::Track(id) if place == Place::Mixer => spot(Spot::Strip(*id)),
            On::Track(id) => spot(Spot::Track(*id)),
            On::Clip(id) => spot(Spot::Clip(*id)),
            On::Note(clip, pitch, start) => spot(Spot::Note(*clip, *pitch, *start)),
            On::Bars(a, b) => {
                let (zero, ppb, seen) = g.ruler?;
                let x = zero + a * ppb..=zero + b * ppb;
                let r = Rect::from_x_y_ranges(x, seen.y_range()).intersect(seen);
                r.is_positive().then_some((None, r, true))
            }
        }
    }
    /// Keeps lights on their targets while the window scrolls and resizes.
    fn follow_lights(&mut self, ctx: &Context) {
        let Some(mut lit) = self.guide.lit.take() else {
            return;
        };
        let place = lit.place;
        let mut any = false;
        for t in &mut lit.targets {
            let still = t.id.and_then(|id| ctx.read_response(id));
            let now = match still {
                Some(r) if find::in_view(&r) => Some(r.interact_rect.intersect(r.rect)),
                _ => match self.locate(ctx, &t.on, place) {
                    Some((id, r, true)) => {
                        t.id = id;
                        Some(r)
                    }
                    _ => None,
                },
            };
            any |= now.is_some();
            t.rect = now;
        }
        let now = self.guide.now;
        if any {
            lit.lost = None;
        } else {
            let since = *lit.lost.get_or_insert(now);
            if self.guide.tour.is_none() && now - since > 0.4 {
                return;
            }
            ctx.request_repaint();
        }
        let old = now - lit.since > STAY;
        self.guide.lit = Some(lit);
        if old && self.guide.tour.is_none() {
            self.guide.dark();
        }
    }
    /// Whether someone just used one of the highlighted things.
    fn used(&self, ctx: &Context) -> bool {
        let Some(lit) = &self.guide.lit else {
            return false;
        };
        let let_go = ctx.input(|i| {
            (i.pointer.any_released())
                .then(|| i.pointer.press_origin().or(i.pointer.interact_pos()))
                .flatten()
        });
        lit.targets.iter().any(|t| {
            let pressed = let_go.zip(t.rect).is_some_and(|(at, r)| {
                r.expand(1.).contains(at) && !self.guide.cards.iter().any(|c| c.contains(at))
            });
            let Some(id) = t.id else { return pressed };
            let clicked = ctx.read_response(id).is_some_and(|r| r.clicked());
            let changed = t.was.is_some() && find::value(ctx, id) != t.was;
            let held = ctx.input(|i| i.pointer.any_down());
            pressed || clicked || changed && !held
        })
    }

    fn paint_guide(&mut self, ctx: &Context) {
        let motion = ctx.style().animation_time > 0.;
        let screen = ctx.screen_rect();
        let layer = LayerId::new(Order::Foreground, Id::new("guide light"));
        let p = ctx.layer_painter(layer);
        let g = &mut self.guide;
        let now = g.now;
        let mut animating = false;
        if let Some((rects, at)) = &g.leaving {
            let t = ((now - at) / 0.18) as f32;
            if t < 1. && motion {
                for r in rects {
                    outline(&p, r.expand(3.), 6., 1., 1. - t, 1. - t);
                }
                animating = true;
            } else if now - at > 1.5 {
                g.leaving = None;
            }
        }
        if let Some(lit) = &mut g.lit {
            let age = (now - lit.since) as f32;
            let rects: Vec<_> = lit.targets.iter().filter_map(|t| t.rect).collect();
            let travel = if motion { TRAVEL } else { 0. };
            let drawn = if motion {
                arrive((age - travel * 0.8) / DRAW)
            } else {
                1.
            };
            // A tour keeps the rest a little darker. A quick look lets it go.
            let rest: f32 = if g.tour.is_some() { 0.3 } else { 0. };
            let fall = glide((age - 1.4) / 0.6);
            let dark = lerp(0.42..=rest, fall) * glide(age / 0.22);
            let holes: Vec<_> = rects.iter().map(|r| r.expand(4.)).collect();
            if motion && !holes.is_empty() {
                dim_around(&p, screen, &holes, dark);
            }
            animating |= motion && age < 2.1;
            // The song pushes the light a little, as it does the logo.
            let beat = if self.playing && motion {
                (1. - self.beat.fract()).powi(3) * (self.meters.master.level() * 8.).min(1.)
            } else {
                0.
            };
            for t in &lit.targets {
                let Some(r) = t.rect else { continue };
                outline(&p, r.expand(3. + beat), 6., drawn, 0.75 + 0.6 * beat, 1.);
            }
            if motion && let Some(first) = rects.first() {
                comet(&p, lit.from, first.center(), age / travel);
            }
            let mut taken: Vec<Rect> = rects.clone();
            let labels = lit.targets.iter_mut().filter(|t| !t.label.is_empty());
            for t in labels {
                if let Some(r) = t.rect {
                    let alpha = if motion {
                        glide((age - travel) / 0.2)
                    } else {
                        1.
                    };
                    let at = tag(&p, screen, (r, &t.label), &mut t.side, &taken, alpha);
                    taken.push(at);
                }
            }
        }
        for (at, size, since) in &g.ticks {
            let t = ((now - since) / f64::from(TICK)) as f32;
            tick_mark(&p, *at, *size, if motion { t } else { 0.5 });
            animating = true;
        }
        let ends = f64::from(TICK);
        g.ticks.retain(|(_, _, since)| now - since < ends);
        if animating {
            ctx.request_repaint();
        }
    }
}

/// A short label beside a highlight, inside the window, off the others and over
/// as little of what is around it as it can.
fn tag(
    p: &Painter,
    screen: Rect,
    (r, label): (Rect, &str),
    side: &mut Option<usize>,
    taken: &[Rect],
    alpha: f32,
) -> Rect {
    let mut job = text::LayoutJob::simple(label.into(), FontId::proportional(13.), FG, 220.);
    job.wrap.max_rows = 3;
    let g = p.layout_job(job);
    let size = g.size() + vec2(18., 10.);
    let beside = [
        pos2(r.center().x - size.x / 2., r.bottom() + 11.),
        pos2(r.center().x - size.x / 2., r.top() - 11. - size.y),
        pos2(r.right() + 11., r.center().y - size.y / 2.),
        pos2(r.left() - 11. - size.x, r.center().y - size.y / 2.),
    ];
    let safe = screen.shrink(6.);
    let place = |at: Pos2| {
        let x =
            at.x.clamp(safe.left(), (safe.right() - size.x).max(safe.left()));
        let y =
            at.y.clamp(safe.top(), (safe.bottom() - size.y).max(safe.top()));
        Rect::from_min_size(pos2(x, y), size)
    };
    let free = |b: &Rect| !taken.iter().any(|t| t.expand(4.).intersects(*b));
    let boxed = beside.map(place);
    let side = *side.get_or_insert_with(|| {
        let around = find::around(p.ctx());
        let hidden = |b: &Rect| -> f32 {
            let over = around.iter().map(|w| w.intersect(*b));
            over.filter(Rect::is_positive).map(|w| w.area()).sum()
        };
        let order = |i: &usize| (!free(&boxed[*i]), hidden(&boxed[*i]) as u32);
        (0..boxed.len()).min_by_key(order).unwrap_or_default()
    });
    let at = boxed[side];
    p.rect(
        at,
        7.,
        FLOATING.gamma_multiply(alpha),
        Stroke::new(1_f32, Color32::from_white_alpha(46).gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
    p.galley_with_override_text_color(at.min + vec2(9., 5.), g, FG.gamma_multiply(alpha));
    at
}

#[cfg(test)]
impl Studio {
    /// The id behind a number that screen readers got.
    pub(super) fn guide_id(&self, ctx: &Context, number: u64) -> Option<Id> {
        ctx.viewport(|v| {
            let state = v.this_pass.accesskit_state.as_ref();
            let last = v
                .prev_pass
                .widgets
                .layer_ids()
                .flat_map(|l| v.prev_pass.widgets.get_layer(l).map(|w| w.id));
            state
                .into_iter()
                .flat_map(|s| s.nodes.keys().copied())
                .chain(last)
                .find(|id| id.value() == number)
        })
    }
    pub(super) fn guide_area(&self, place: Place) -> Option<Rect> {
        self.guide.areas.get(&place).copied()
    }
    pub(super) fn guide_ask(&mut self, what: Request, reply: Reply) {
        self.guide.asking = None;
        self.guide.tested = Some(((what, reply), None));
    }
    /// Where the lights are, once their targets are in view.
    pub(super) fn guide_lit(&self) -> Vec<Rect> {
        let lit = self.guide.lit.iter();
        lit.flat_map(|l| l.targets.iter().filter_map(|t| t.rect))
            .collect()
    }
    /// The tour's step, counted from one.
    pub(super) fn guide_step(&self) -> Option<usize> {
        self.guide.tour.as_ref().map(|w| w.at + 1)
    }
    pub(super) fn guide_steps(&self) -> usize {
        self.guide.tour.as_ref().map_or(0, |w| w.route.steps.len())
    }
    pub(super) fn guide_card(&self) -> Rect {
        self.guide.cards.first().copied().unwrap_or(Rect::NOTHING)
    }
    pub(super) fn guide_asks(&self) -> bool {
        self.guide.asking.is_some()
    }
    pub(super) fn guide_glides(&self) -> bool {
        self.guide.glide.is_some() || self.guide.notes.is_some()
    }
    pub(super) fn guide_close(&mut self, ctx: &Context) {
        Popup::close_all(ctx);
        self.uncover(ctx, Place::Arrangement);
        self.floating = Default::default();
        self.inserts = Default::default();
        self.library.open = false;
        self.workspace.browser = false;
        self.recording.open = false;
    }
}
