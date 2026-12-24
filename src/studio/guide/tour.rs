//! A tour runs here from start to end. Its steps arrive together, so moving on,
//! going back and noticing what someone did need nothing from outside.
use super::*;
use crate::producer::places;
use serde_json::json;

/// Saved tours are a short list of favorites.
const KEPT: usize = 40;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Extra {
    Providers,
    Finish,
}
/// How things were when a step began.
#[derive(Default)]
struct Before {
    playing: bool,
    busy: bool,
    open: bool,
    song: Option<Project>,
}
pub(super) struct Walk {
    pub route: Route,
    pub at: usize,
    pub since: f64,
    before: Before,
    /// When this step was finished. The next one follows its tick.
    pub done: Option<f64>,
    /// Show me is on its way to the target.
    pub showing: Option<f64>,
    pub intro: bool,
    back: Option<Box<View>>,
}
impl Walk {
    pub fn new(route: Route) -> Self {
        Self {
            route,
            at: 0,
            since: 0.,
            before: Default::default(),
            done: None,
            showing: None,
            intro: false,
            back: None,
        }
    }
    pub fn step(&self) -> &Step {
        &self.route.steps[self.at]
    }
    pub fn last(&self) -> bool {
        self.at + 1 == self.route.steps.len()
    }
    pub fn extra(&self) -> Option<Extra> {
        if !self.intro {
            return None;
        }
        if self.last() {
            return Some(Extra::Finish);
        }
        (self.step().go.place == Some(Place::Producer)).then_some(Extra::Providers)
    }
}

/// The first look around. The names of its controls are checked by a test.
pub(super) fn intro(p: &Project, find: &str) -> anyhow::Result<Route> {
    let clip = (0..p.tracks.len())
        .filter(|&i| p.tracks[i].sound != Sound::Audio && !p.tracks[i].clips.is_empty())
        // The first one is often open already, and drums show no melody.
        .min_by_key(|&i| (i == 0, p.tracks[i].sound == Sound::Drums, i));
    let demo = p.name == Project::demo().name;
    let yours = if demo {
        " This demo song is yours to change."
    } else {
        ""
    };
    let first = format!("Press Play, or the spacebar.{yours}");
    let undo = format!(
        "Undo takes back any change, including Producer’s. Press {find} to find anything else by name."
    );
    let mut tour: Tour = serde_json::from_value(json!({"name":"Around Vibe","steps":[
        {"text":first,
         "show":{"highlight":["Play or pause"]},"done":"play"},
        {"text":"Each row is a track and each block is a clip. Drag a clip to move it, or drag its edge to change its length.",
         "show":{"place":"arrangement"}},
        {"text":"Click this clip to see its notes in the editor below.",
         "show":{"place":"piano_roll","highlight":[{"track":clip.unwrap_or(0),"clip":0}]},"done":"use"},
        {"text":"The editor also holds the rack, automation and lyrics. Open the Mixer.",
         "show":{"place":"piano_roll","highlight":["Mixer"]},"done":{"open":"mixer"}},
        {"text":"Every track has a fader, pan, effects and sends. The master is on the right.",
         "show":{"place":"mixer"}},
        {"text":"Record your voice, an instrument or a MIDI keyboard. The first time, Vibe asks which input to use.",
         "show":{"highlight":["Record audio"]}},
        {"text":"The Browser has sounds, loops and presets. Drag one into the song.",
         "show":{"highlight":["Browser"]}},
        {"text":"Tell Producer what you want, such as “make the bass busier in bar 5”, and it edits the song. It works through an AI app you sign in to.",
         "show":{"place":"producer"}},
        {"text":undo,"show":{"highlight":["Undo"]}}
    ]}))?;
    if clip.is_none() {
        // An empty song has no clip to open.
        tour.steps.remove(2);
    }
    tour.adapt(p)
}

/// Whether Show me may press a control. Anything that deletes, saves, records,
/// signs in or changes settings is left to the person.
fn safe(name: &str, place: Place) -> bool {
    const HANDS_OFF: [&str; 24] = [
        "delete",
        "remove",
        "clear",
        "record",
        "export",
        "sign",
        "close",
        "save",
        "import",
        "restore",
        "reset",
        "transcribe",
        "new",
        "open",
        "quit",
        "send",
        "upload",
        "share",
        "load",
        "bounce",
        "freeze",
        "minimize",
        "maximize",
        "update",
    ];
    let name = name.to_lowercase();
    let words = || name.split(|c: char| !c.is_alphanumeric());
    let own = place < Place::Effects
        && !matches!(
            place,
            Place::FileMenu | Place::ExportMenu | Place::Producer | Place::Threads
        )
        || matches!(
            place,
            Place::Effects | Place::MasterEffects | Place::Instrument
        );
    own && !words().any(|w| HANDS_OFF.contains(&w))
}

impl Studio {
    pub(super) fn start_intro(&mut self, ctx: &Context) {
        self.leave_welcome();
        self.guide.note = None;
        let keys = self.key_hint(super::super::shortcuts::Command::Palette);
        match intro(&self.project, &keys) {
            Ok(route) => {
                let mut walk = Walk::new(route);
                walk.intro = true;
                self.start_tour(ctx, walk);
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }
    /// The first look around again, from Settings or Find any action.
    pub(in crate::studio) fn look_around(&mut self, ctx: &Context) {
        self.settings_open = false;
        self.start_intro(ctx);
    }
    pub(super) fn leave_welcome(&mut self) {
        if std::mem::take(&mut self.guide.welcome) {
            self.guide.say(
                "Take the tour any time from Settings · Updates & about".into(),
                None,
            );
        }
        let mut prefs = self.producer.studio_prefs();
        prefs.toured = true;
        self.producer.set_studio_prefs(prefs);
    }
    pub(super) fn start_tour(&mut self, ctx: &Context, mut walk: Walk) {
        ctx.enable_accesskit();
        self.guide.note = None;
        self.guide.asking = None;
        walk.back = Some(Box::new(self.view(ctx)));
        self.guide.tour = Some(walk);
        self.tour_step(ctx, 0);
    }
    fn tour_step(&mut self, ctx: &Context, at: usize) {
        let now = self.guide.now;
        let (playing, busy) = (self.playing, self.producer.busy());
        let song = self.project.clone();
        let Some(walk) = &mut self.guide.tour else {
            return;
        };
        walk.at = at.min(walk.route.steps.len() - 1);
        walk.since = now;
        walk.done = None;
        walk.showing = None;
        let go = walk.step().go.clone();
        let wanted = match &walk.step().done {
            Done::Open(name) => Place::named(name),
            _ => None,
        };
        let open = wanted.is_some_and(|p| self.place_open(ctx, p));
        if let Some(walk) = &mut self.guide.tour {
            walk.before = Before {
                playing,
                busy,
                open,
                song: Some(song),
            };
        }
        Popup::close_all(ctx);
        self.start_move(ctx, go, None);
    }
    pub(super) fn tour_next(&mut self, ctx: &Context) {
        let Some(walk) = &self.guide.tour else { return };
        if walk.last() {
            self.end_tour(true);
        } else {
            self.tour_step(ctx, walk.at + 1);
        }
    }
    pub(super) fn tour_back(&mut self, ctx: &Context) {
        let Some(walk) = &self.guide.tour else { return };
        self.tour_step(ctx, walk.at.saturating_sub(1));
    }
    /// Returns to the step someone wandered away from.
    pub(super) fn tour_return(&mut self, ctx: &Context) {
        let Some(walk) = &self.guide.tour else { return };
        let go = walk.step().go.clone();
        self.start_move(ctx, go, None);
    }
    pub(super) fn end_tour(&mut self, finished: bool) {
        let Some(walk) = self.guide.tour.take() else {
            return;
        };
        self.guide.going = None;
        self.guide.dark();
        self.guide.card_at = None;
        let text = match (finished, walk.intro) {
            (true, true) => "That’s the tour".into(),
            (true, false) => format!("Finished · {}", walk.route.name),
            (false, true) => "Take the tour any time from Settings · Updates & about".into(),
            (false, false) => format!("Left the tour · {}", walk.route.name),
        };
        self.guide.say(text, walk.back.filter(|_| !walk.intro));
        if finished {
            let at = self.guide.last_card();
            self.guide.ticks.push((at, 34., self.guide.now));
        }
    }
    pub(super) fn follow_tour(&mut self, ctx: &Context) {
        let now = self.guide.now;
        let Some(walk) = &self.guide.tour else { return };
        if let Some(at) = walk.done {
            ctx.request_repaint();
            if now - at > f64::from(TICK) * 0.8 {
                self.tour_next(ctx);
            }
            return;
        }
        if let Some(at) = walk.showing {
            ctx.request_repaint();
            if now - at > 0.5 {
                self.show_step(ctx);
            }
            return;
        }
        // A place that was open counts once it has closed, as this step does itself.
        if let Done::Open(name) = &walk.step().done
            && let Some(place) = Place::named(name)
            && !self.place_open(ctx, place)
            && let Some(walk) = &mut self.guide.tour
        {
            walk.before.open = false;
        }
        let Some(walk) = &self.guide.tour else { return };
        let was = &walk.before;
        let did = match &walk.step().done {
            Done::Next => false,
            Done::Play => self.playing && !was.playing,
            Done::Change => was.song.as_ref().is_some_and(|s| *s != self.project),
            Done::Message => self.producer.busy() && !was.busy,
            Done::Open(name) => {
                let place = Place::named(name);
                !was.open && place.is_some_and(|p| self.place_open(ctx, p))
            }
            Done::Use => now - walk.since > 0.1 && self.used(ctx),
        };
        if did {
            self.step_done();
        }
    }
    fn step_done(&mut self) {
        let now = self.guide.now;
        let at = self.guide.lit.as_ref();
        let at = at.and_then(|l| l.targets.first()?.rect).map(|r| r.center());
        self.guide
            .ticks
            .push((at.unwrap_or(self.guide.last_card()), 20., now));
        if let Some(walk) = &mut self.guide.tour {
            walk.done = Some(now);
        }
    }
    /// Whether Show me can do this step.
    pub(super) fn can_show(&self) -> bool {
        let Some(walk) = &self.guide.tour else {
            return false;
        };
        let step = walk.step();
        if !step.edits.is_empty() {
            // Written for this song, with its tracks where they were.
            let now = self.project.tracks.iter().map(|t| t.id.0);
            return now.eq(walk.route.tracks.iter().copied());
        }
        match &step.done {
            Done::Play => !self.playing,
            Done::Use | Done::Open(_) => self.pressable().is_some(),
            _ => false,
        }
    }
    fn pressable(&self) -> Option<Id> {
        let t = self.guide.lit.as_ref()?.targets.first()?;
        let On::Control(name, _, home) = &t.on else {
            return None;
        };
        t.id.filter(|_| safe(name, home.unwrap_or(Place::TopBar)))
    }
    pub(super) fn begin_show(&mut self) {
        let now = self.guide.now;
        if let Some(lit) = &mut self.guide.lit {
            // The light sets out again, and does the step when it lands.
            lit.since = now;
            lit.from = self.guide.card_at.unwrap_or(lit.from) + vec2(150., 60.);
        }
        if let Some(walk) = &mut self.guide.tour {
            walk.showing = Some(now);
        }
    }
    fn show_step(&mut self, ctx: &Context) {
        let Some(walk) = &mut self.guide.tour else {
            return;
        };
        walk.showing = None;
        let step = walk.step().clone();
        if !step.edits.is_empty() {
            match places::practice(&step.edits, &self.project) {
                // Undo takes it back like any other edit.
                Ok(song) => {
                    self.glow.follow(&self.project, &song);
                    self.guide.practiced = Some(song);
                    self.step_done();
                }
                Err(e) => self.guide.say(format!("{e:#}"), None),
            }
        } else if step.done == Done::Play {
            self.play();
        } else if let Some(id) = self.pressable() {
            self.guide.press(id);
        }
        ctx.request_repaint();
    }

    /// For pictures, `VIBE_TOUR` is a step of the first look around, or 0 for
    /// the welcome, or something to show as Producer writes it. True once it has
    /// settled on screen.
    pub(in crate::studio) fn guide_ready(&mut self, ctx: &Context) -> bool {
        let Ok(step) = std::env::var("VIBE_TOUR") else {
            return true;
        };
        let now = self.guide.now;
        if let Ok(show) = serde_json::from_str::<crate::producer::places::Show>(&step) {
            if self.guide.pictured.is_none()
                && let Ok(go) = show.resolve(&self.project)
            {
                self.guide.pictured = Some(now);
                self.start_move(ctx, go, None);
            }
            let lit = self.guide.lit.as_ref();
            return lit.is_some_and(|l| now - l.since > 2.4);
        }
        let step = step.parse::<usize>().unwrap_or(0);
        if step == 0 {
            self.guide.welcome = true;
            return *self.guide.pictured.get_or_insert(now) + 0.6 < now;
        }
        if self.guide.pictured.is_none() {
            self.guide.pictured = Some(now);
            self.start_intro(ctx);
            self.tour_step(ctx, step - 1);
        }
        let lit = self.guide.lit.as_ref();
        lit.is_some_and(|l| now - l.since > 2.4)
    }

    /// Where saved tours are kept.
    fn tours_file() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        Some(std::env::home_dir()?.join(".vibe/tours.json"))
    }
    pub(in crate::studio) fn saved_tours(&mut self) -> &[Tour] {
        self.guide.saved.get_or_insert_with(|| {
            let text = Self::tours_file().and_then(|f| std::fs::read(f).ok());
            text.and_then(|t| serde_json::from_slice(&t).ok())
                .unwrap_or_default()
        })
    }
    pub(super) fn tour_saved(&mut self) -> bool {
        let name = self.guide.tour.as_ref().map(|w| w.route.name.clone());
        name.is_some_and(|name| self.saved_tours().iter().any(|t| t.name == name))
    }
    /// Keeps this tour, or lets it go.
    pub(super) fn keep_tour(&mut self) {
        let Some(walk) = &self.guide.tour else { return };
        let mut plan = walk.route.plan.clone();
        plan.name.clone_from(&walk.route.name);
        let had = self.tour_saved();
        let mut all = self.saved_tours().to_vec();
        all.retain(|t| t.name != plan.name);
        if !had {
            all.insert(0, plan);
            all.truncate(KEPT);
        }
        if let Some(file) = Self::tours_file()
            && let Err(e) = files::atomic(&file, |w| Ok(serde_json::to_writer(w, &all)?))
        {
            self.status = format!("Could not save the tour. {e:#}");
            return;
        }
        self.guide.saved = Some(all);
    }
    pub(in crate::studio) fn run_tour(&mut self, ctx: &Context, tour: &Tour) {
        match tour.adapt(&self.project) {
            Ok(route) => self.start_tour(ctx, Walk::new(route)),
            Err(e) => self.status = format!("{e:#}"),
        }
    }
    /// Shows a control from the list, wherever it is.
    pub(in crate::studio) fn point_at(&mut self, ctx: &Context, c: &places::Control) {
        let show = json!({"place":c.place.name(),"highlight":[c.name]});
        let show = serde_json::from_value::<places::Show>(show);
        match show
            .map_err(Into::into)
            .and_then(|s| s.resolve(&self.project))
        {
            Ok(go) => {
                if self.guide.tour.is_some() {
                    self.end_tour(false);
                }
                self.start_move(ctx, go, None);
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }
}

#[test]
fn the_first_look_around_works_in_any_song() {
    for song in [Project::demo(), Project::default()] {
        let route = intro(&song, "Ctrl+K").unwrap();
        assert!((6..=10).contains(&route.steps.len()));
        assert!(route.steps.iter().all(|s| s.text.chars().count() < 190));
    }
    assert!(safe("Mixer", Place::PianoRoll) && safe("Mute", Place::Mixer));
    for (name, place) in [
        ("Record audio", Place::TopBar),
        ("Delete", Place::Mixer),
        ("Sign in", Place::Providers),
        ("Follow playhead", Place::General),
        ("Export", Place::TopBar),
    ] {
        assert!(!safe(name, place), "{name}");
    }
}
