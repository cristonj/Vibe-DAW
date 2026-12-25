//! Passages to compare by ear in a Cue reply. Each names two checkpoints and the
//! beats to hear, never audio. Both are rendered in the background and loop at the
//! same place. One answer, Keep or Discard, covers everything the reply changed.
//! See docs/listening-cards.md.
use super::*;
use crate::{
    audio::EXPORT_RATE,
    dsp::analysis,
    files::Sample,
    model::{Clip, MAX_BEATS, MeterMap, Sound, Track},
    producer::actions::{Action, ListenSpot, MAX_LISTEN_SPOTS},
    versions::{Repo, Settled, Timeline},
    work::{Part, Progress, Work},
};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Rendered comparisons to keep. Each holds up to a minute of stereo sound.
const KEPT: usize = 4;
const COLUMNS: usize = 96;
/// Sound before the passage, so echoes and reverbs already ring when it starts.
const LEAD: f64 = 3.;
/// The older version can be at a much slower tempo than the 30 seconds asked for.
const MAX_SECONDS: f64 = 90.;
/// The most volume matching turns a version down.
const MAX_MATCH_DB: f32 = 18.;
const MAX_WHY: usize = 300;

/// What the musician decided about everything a reply changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Decision {
    Kept,
    Discarded,
}

/// The rating of an older card. See [`ListenCard::verdict`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    Before,
    After,
    Same,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Side {
    #[default]
    Before,
    After,
}

/// The thread, the turn in it and the card in that turn.
pub(crate) type CardKey = (u64, usize, usize);

/// A passage saved with the reply that offered it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct ListenCard {
    pub name: String,
    /// Beats in the later version.
    pub from: f32,
    pub to: f32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// A version name until history knows the checkpoint, then its hash. None is
    /// the song before or after this reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_ref: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before_label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub after_label: String,
    /// Cards were rated before they had Keep and Discard. A rating is not a decision
    /// about the song, so these only stay in the saved thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl ListenCard {
    /// `staged` are the alternatives of the same reply. Each is compared with the
    /// song it grew from unless the reply says otherwise.
    fn new(spot: ListenSpot, staged: &[String]) -> Self {
        let tidy = |r: Option<String>| r.map(|r| r.trim().to_owned());
        let label = |r: &Option<String>| match r.as_deref() {
            Some("HEAD") => "Current".into(),
            Some(r) if !r.contains('~') && !is_hash(r) => r.chars().take(80).collect(),
            _ => String::new(),
        };
        let after_ref = tidy(spot.after);
        let origin = after_ref.as_ref().filter(|a| staged.contains(a));
        let before_ref = tidy(spot.before).or_else(|| origin.map(|a| format!("{a}~1")));
        Self {
            name: spot.name.trim().to_owned(),
            from: spot.from,
            to: spot.to,
            note: spot.note.trim().to_owned(),
            before_label: label(&before_ref),
            after_label: label(&after_ref),
            before_ref,
            after_ref,
            ..Self::default()
        }
    }
    fn side_name(&self, side: Side) -> &str {
        let (label, plain) = match side {
            Side::Before => (&self.before_label, "Before"),
            Side::After => (&self.after_label, "After"),
        };
        if label.is_empty() { plain } else { label }
    }
    pub(super) fn validate(&self) -> Result<()> {
        let short = |s: &str, most| s.chars().count() <= most;
        let refs = [&self.before_ref, &self.after_ref];
        ensure!(
            short(&self.name, 80)
                && short(&self.note, 180)
                && short(&self.before_label, 80)
                && short(&self.after_label, 80)
                && short(&self.why, MAX_WHY)
                && refs.into_iter().flatten().all(|r| short(r, 140))
                && self.from.is_finite()
                && self.to.is_finite()
                && self.from >= 0.
                && self.to - self.from >= 1.
                && self.to <= MAX_BEATS,
            "Invalid listening card."
        );
        Ok(())
    }
    /// Replaces names with the checkpoints they mean now, so that later edits on
    /// those versions never change what the card compares. Returns true if it did.
    fn pin(&mut self, turn: Option<u64>, versions: &Timeline) -> bool {
        if [&self.before_ref, &self.after_ref]
            .into_iter()
            .all(|r| r.as_deref().is_some_and(is_hash))
        {
            return false;
        }
        let own = turn.and_then(|id| versions.turn_pair(id));
        if turn.is_some() && own.is_none() {
            // The reply's own checkpoint is still being written.
            return false;
        }
        let named = self.before_ref.is_some() || self.after_ref.is_some();
        let (before, after) = own.unzip();
        let mut changed = false;
        for (side, own) in [(&mut self.before_ref, before), (&mut self.after_ref, after)] {
            let found = match side.as_deref() {
                Some(r) if is_hash(r) => None,
                Some(name) => versions.find(name),
                None if named => own.or_else(|| versions.find("HEAD")),
                None => own,
            };
            if found.is_some() {
                *side = found;
                changed = true;
            }
        }
        changed
    }
}

/// Moves the passages to compare out of a reply's actions.
pub(super) fn take_cards(actions: &mut Vec<Action>) -> Vec<ListenCard> {
    let staged: Vec<_> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Alternative { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut cards = vec![];
    actions.retain_mut(|a| {
        let Action::Listen { spots } = a else {
            return true;
        };
        let spots = std::mem::take(spots).into_iter();
        cards.extend(spots.map(|spot| ListenCard::new(spot, &staged)));
        false
    });
    cards.truncate(MAX_LISTEN_SPOTS);
    cards
}

fn bars(meter: &MeterMap, from: f32, to: f32) -> String {
    let first = meter.bar_at(from);
    let last = meter.bar_before(to).max(first);
    if first == last {
        format!("Bar {first}")
    } else {
        format!("Bars {first}–{last}")
    }
}

/// One version of a passage.
struct Heard {
    sample: Arc<Sample>,
    /// The tempo at which the passage takes as long as it did in its song.
    bpm: f32,
    /// What brings it down to the quieter version.
    gain_db: f32,
    peaks: Vec<f32>,
}
/// Both versions of a passage, ready to loop.
pub(crate) struct Rendered {
    /// One clip over the passage. Both sides share its identity, so the player
    /// crossfades between them and keeps the beat.
    song: Project,
    heard: [Heard; 2],
    note: Option<String>,
}
impl Rendered {
    fn song(&self, side: Side) -> Project {
        let h = &self.heard[side as usize];
        let mut song = self.song.clone();
        song.bpm = h.bpm;
        song.samples = vec![h.sample.clone()];
        // Already mixed. Use the raw frozen path and compensate for center pan.
        let at = song.clock().seconds(song.tracks[0].clips[0].start.into());
        song.tracks[0].frozen = Some(crate::model::Frozen {
            sample: 0,
            spans: vec![crate::model::FrozenSpan {
                start: (at * f64::from(EXPORT_RATE)).round() as u64,
                sample: 0,
            }],
        });
        song.tracks[0].volume_db = h.gain_db + 10. * std::f32::consts::LOG10_2;
        song
    }
}

fn excerpt(p: &Project, from: f32, to: f32, progress: Part) -> Result<Vec<[f32; 2]>> {
    let clock = p.clock();
    let start = clock.seconds(from.into());
    let lead = (clock.beat((start - LEAD).max(0.)) as f32).min(from);
    let frame = |seconds: f64| (seconds * f64::from(EXPORT_RATE)).round() as usize;
    let (first, start) = (frame(clock.seconds(lead.into())), frame(start));
    let end = frame(clock.seconds(to.into()));
    let cancel = progress.frames((end - first) as f64);
    let raw = crate::audio::render_range(p, lead, to, None, true, &cancel)?;
    let mut frames: Vec<_> = raw.into_iter().skip(start - first).collect();
    // Past the end of the song there is silence.
    frames.resize(end - start, [0.; 2]);
    // The loop turns back in the middle of the music. Keep that from clicking.
    let n = frames.len();
    let edge = (EXPORT_RATE as usize / 300).min(n / 2);
    for i in 0..edge {
        let gain = i as f32 / edge as f32;
        for at in [i, n - 1 - i] {
            frames[at] = frames[at].map(|v| v * gain);
        }
    }
    Ok(frames)
}

/// Renders beats `from..to` of `after`, and the same bars of `before`.
fn render_pair(
    before: &Project,
    after: &Project,
    from: f32,
    to: f32,
    progress: &Progress,
) -> Result<Rendered> {
    let beats = to - from;
    // An earlier meter change moves beats, but the musician thinks in bars.
    let bar = after.meter.bar_at(from);
    let into = from - after.meter.bar_start(bar);
    let start = (before.meter.bar_start(bar) + into).clamp(0., MAX_BEATS - beats);
    let sides = [(before, start), (after, from)];
    let seconds = sides.map(|(p, at)| p.clock().span(at.into(), (at + beats).into()));
    ensure!(
        seconds.iter().all(|s| (0.05..=MAX_SECONDS).contains(s)),
        "This passage is too long to compare."
    );
    let mut sound = vec![];
    for (i, (p, at)) in sides.into_iter().enumerate() {
        let half = i as f64 * 0.5;
        sound.push(excerpt(p, at, at + beats, progress.part(half, half + 0.5))?);
        progress.check()?;
    }
    let loudness: Vec<_> = sound
        .iter()
        .map(|f| analysis::levels(f, EXPORT_RATE).lufs.filter(|l| *l > -60.))
        .collect();
    let gains = match loudness[..] {
        [Some(a), Some(b)] => [a, b].map(|l| (a.min(b) - l).max(-MAX_MATCH_DB)),
        _ => [0.; 2],
    };
    let mut clip = Clip::new("Comparison", from, beats);
    clip.sample = Some(0);
    let mut track = Track::new("Comparison", Sound::Audio);
    track.clips.push(clip);
    let mut sound = sound.into_iter();
    let heard = [0, 1].map(|i| {
        let frames = sound.next().unwrap_or_default();
        Heard {
            peaks: peaks(&frames),
            sample: Sample::sparse(frames, EXPORT_RATE),
            bpm: (f64::from(beats) * 60. / seconds[i]) as f32,
            gain_db: gains[i],
        }
    });
    Ok(Rendered {
        song: Project {
            name: "Comparison".into(),
            meter: after.meter.clone(),
            tracks: vec![track],
            ..Project::default()
        },
        note: ((seconds[0] - seconds[1]).abs() > 0.02)
            .then(|| format!("The tempo differs. Both start at bar {bar}.")),
        heard,
    })
}
fn peaks(frames: &[[f32; 2]]) -> Vec<f32> {
    let n = frames.len();
    (0..COLUMNS)
        .map(|i| {
            let from = (i * n / COLUMNS).min(n);
            let to = ((i + 1) * n / COLUMNS).max(from + 1).min(n);
            let loud = frames[from..to].iter().flatten();
            loud.fold(0_f32, |top, v| top.max(v.abs()))
        })
        .collect()
}

/// What a card plays, apart from its words.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Excerpt {
    before: String,
    after: String,
    from: u32,
    to: u32,
}
impl Excerpt {
    /// None until both checkpoints are known.
    fn of(card: &ListenCard) -> Option<Self> {
        let hash = |r: &Option<String>| r.clone().filter(|r| is_hash(r));
        Some(Self {
            before: hash(&card.before_ref)?,
            after: hash(&card.after_ref)?,
            from: card.from.to_bits(),
            to: card.to.to_bits(),
        })
    }
}
struct Render {
    card: CardKey,
    excerpt: Excerpt,
    work: Work<Rendered>,
    /// Plays as soon as it is ready.
    wanted: bool,
}
impl Drop for Render {
    fn drop(&mut self) {
        self.work.progress.cancel();
    }
}

/// What a card asks the studio for.
pub(crate) enum Wish {
    Play(CardKey, Arc<Rendered>),
    /// The card that plays has another side now.
    Switch,
    Stop,
    GoTo(f32, f32),
}

/// The comparisons of one thread: sound, choices of what to hear and requests.
#[derive(Default)]
pub(crate) struct Listening {
    kept: Vec<(Excerpt, Arc<Rendered>)>,
    troubles: HashMap<Excerpt, String>,
    render: Option<Render>,
    /// Passages rendered once before anyone asked, so their waveforms show.
    prepared: HashSet<Excerpt>,
    /// Nothing plays or records, so there is time to prepare.
    pub(super) quiet: bool,
    sides: HashMap<CardKey, Side>,
    playing: Option<(CardKey, Arc<Rendered>)>,
    pub(super) wishes: Vec<Wish>,
    /// A turn to keep (true) or discard.
    pub(super) decision: Option<(u64, bool)>,
    /// Why the last answer for a turn did nothing.
    refusals: HashMap<u64, String>,
}
impl Listening {
    pub(crate) fn stop_pending(&mut self) {
        if let Some(render) = &mut self.render {
            render.wanted = false;
        }
    }
    pub(super) fn cancel(&mut self) {
        if let Some(render) = self.render.take() {
            self.prepared.remove(&render.excerpt);
        }
    }
    fn side(&self, card: CardKey) -> Side {
        self.sides.get(&card).copied().unwrap_or_default()
    }
    fn find(&self, excerpt: &Excerpt) -> Option<Arc<Rendered>> {
        let mut kept = self.kept.iter();
        kept.find(|(e, _)| e == excerpt).map(|(_, r)| r.clone())
    }
    fn start(&mut self, card: CardKey, excerpt: Excerpt, repo: Repo, wanted: bool) {
        self.cancel();
        self.prepared.insert(excerpt.clone());
        self.troubles.remove(&excerpt);
        let e = excerpt.clone();
        let work = Work::spawn("Comparison", move |progress| {
            let open = |hash: &str| {
                let song = repo.checkout(hash);
                song.context("A version of this passage is no longer in the song's history.")
            };
            let before = open(&e.before)?;
            progress.check()?;
            let after = open(&e.after)?;
            progress.check()?;
            let (from, to) = (f32::from_bits(e.from), f32::from_bits(e.to));
            render_pair(&before, &after, from, to, progress)
        });
        self.render = Some(Render {
            card,
            excerpt,
            work,
            wanted,
        });
    }
    /// A card that waited to be heard and just became ready.
    pub(crate) fn poll(&mut self, ctx: &Context) -> Option<(CardKey, Arc<Rendered>)> {
        let render = self.render.as_ref()?;
        let Some(result) = render.work.poll() else {
            ctx.request_repaint_after(Duration::from_millis(60));
            return None;
        };
        let (card, excerpt, wanted) = (render.card, render.excerpt.clone(), render.wanted);
        self.render = None;
        ctx.request_repaint();
        match result {
            Ok(rendered) => {
                let rendered = Arc::new(rendered);
                if self.kept.len() >= KEPT {
                    self.kept.remove(0);
                }
                self.kept.push((excerpt, rendered.clone()));
                wanted.then_some((card, rendered))
            }
            Err(e) => {
                self.troubles.insert(excerpt, format!("{e:#}"));
                None
            }
        }
    }
    pub(crate) fn play(&mut self, card: CardKey, rendered: Arc<Rendered>) {
        self.playing = Some((card, rendered));
    }
    /// The chosen card and side as a song that loops over the passage.
    pub(crate) fn song(&self) -> Option<(CardKey, Project)> {
        let (card, rendered) = self.playing.as_ref()?;
        Some((*card, rendered.song(self.side(*card))))
    }
}

#[cfg(test)]
impl Listening {
    /// Has a card playing without an audio device.
    pub(crate) fn rehearse(&mut self, card: CardKey, song: &Project, from: f32, to: f32) {
        let rendered = render_pair(song, song, from, to, &Progress::default()).unwrap();
        self.play(card, Arc::new(rendered));
    }
    pub(crate) fn choose_after(&mut self, card: CardKey) {
        self.sides.insert(card, Side::After);
    }
}

impl Producer {
    /// Ties the newest reply's cards to checkpoints once those exist.
    pub(super) fn pin_cards(&mut self, versions: &Timeline) -> bool {
        if self.pending.is_some() || self.landed.is_some() {
            return false;
        }
        let Some(turn) = self.history.last_mut() else {
            return false;
        };
        let id = turn.work.checkpoint;
        let mut changed = false;
        for card in &mut turn.work.listen {
            changed |= card.pin(id, versions);
        }
        changed
    }
    /// Brings the cards up to date with answers that were checked against the song's
    /// history, and with undo and redo. True if a thread needs saving.
    pub(super) fn settle_cards(&mut self, history: &mut crate::model::History) -> bool {
        let answers = std::mem::take(&mut history.versions.settled);
        let moved = std::mem::take(&mut history.moved);
        if answers.is_empty() && moved.is_empty() {
            return false;
        }
        // A branched thread shows the same turn, so every thread hears of it.
        let mut changed = self.settle_own(&answers, &moved);
        for a in &mut self.chats {
            changed |= a.settle_own(&answers, &moved);
        }
        changed
    }
    fn settle_own(&mut self, answers: &[Settled], moved: &[(u64, bool)]) -> bool {
        let mut changed = false;
        for work in self.history.iter_mut().map(|t| &mut t.work) {
            let Some(id) = work.checkpoint.filter(|_| !work.listen.is_empty()) else {
                continue;
            };
            let old = work.decision;
            for answer in answers.iter().filter(|a| a.turn == id) {
                if let Some(why) = &answer.trouble {
                    self.listening.refusals.insert(id, why.clone());
                } else {
                    self.listening.refusals.remove(&id);
                    work.decision = Some(if answer.keep {
                        Decision::Kept
                    } else {
                        Decision::Discarded
                    });
                }
            }
            for (_, present) in moved.iter().filter(|(turn, _)| *turn == id) {
                self.listening.refusals.remove(&id);
                work.decision = (!present).then_some(Decision::Discarded);
            }
            changed |= old != work.decision;
        }
        changed
    }
}

/// Whether Keep and Discard mean anything for a reply's cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    /// The edit is in this song's history.
    Open,
    /// Its checkpoint is still being written.
    Waiting,
    /// Its checkpoint is not in this song's history.
    Missing,
    /// The cards compare other versions than the edit, or there was none.
    Comparison,
}
fn standing(work: &conversations::Work, versions: &Timeline, landing: bool) -> Standing {
    let Some(turn) = work.checkpoint else {
        return if landing {
            Standing::Waiting
        } else {
            Standing::Comparison
        };
    };
    let parts = versions.turn_parts(turn);
    let after = |c: &ListenCard| c.after_ref.clone().filter(|r| is_hash(r));
    if parts.is_empty() {
        return if work.listen.iter().all(|c| after(c).is_some()) {
            Standing::Missing
        } else {
            Standing::Waiting
        };
    }
    let own = |c: &ListenCard| match after(c) {
        Some(hash) => parts.contains(&hash.as_str()),
        None => c.after_ref.is_none(),
    };
    if work.listen.iter().any(own) {
        Standing::Open
    } else {
        Standing::Comparison
    }
}
/// Keep and Discard under the cards replace the reply's other ways back.
pub(super) fn decides(work: &conversations::Work, versions: &Timeline) -> bool {
    !work.listen.is_empty()
        && (work.decision.is_some() || standing(work, versions, false) == Standing::Open)
}

/// What the cards of a reply need to know about the studio.
pub(super) struct Room<'a> {
    pub meter: &'a MeterMap,
    pub repo: Option<&'a Repo>,
    pub versions: &'a Timeline,
    /// The card that plays and the beat it is at.
    pub heard: Option<(CardKey, f32)>,
}

const ROW: f32 = 42.;
/// Room for the key and the name before a waveform starts.
const NAME: f32 = 92.;

/// One version of a passage. All of it is the key that plays, switches and stops.
fn row(
    ui: &mut Ui,
    name: &str,
    on: bool,
    playhead: Option<f32>,
    caption: Option<&str>,
    level: impl Fn(usize) -> f32,
) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let verb = if on { "Stop" } else { "Listen to" };
    hit.widget_info(|| {
        let what = format!("{verb} {name}");
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, what)
    });
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let lit = on || hit.hovered() || hit.has_focus();
    p.rect_filled(r, 6., if lit { RAISED } else { BASE });
    let edge = if on || hit.has_focus() {
        ACCENT
    } else {
        BORDER
    };
    p.rect_stroke(r, 6., Stroke::new(1_f32, edge), StrokeKind::Inside);
    let glyph = if on { Icon::Stop } else { Icon::Play };
    let ink = if lit { FG } else { DIM };
    icon(&p, r.left_center() + vec2(15., 0.), glyph, ink);
    let mut job = text::LayoutJob::simple_singleline(name.into(), bold(12.), ink);
    job.wrap = text::TextWrapping::truncate_at_width(NAME - 36.);
    let g = p.layout_job(job);
    p.galley(
        ink_origin(&g, r.left_center() + vec2(28., 0.), Align::Min),
        g,
        ink,
    );
    let wave = Rect::from_min_max(r.min + vec2(NAME, 6.), r.max - vec2(9., 6.));
    if let Some(caption) = caption {
        text(
            &p,
            wave.left_center(),
            Align2::LEFT_CENTER,
            caption,
            12.,
            DIM,
        );
    } else {
        let step = wave.width() / COLUMNS as f32;
        let ink = if on { MINT } else { DIM.gamma_multiply(0.7) };
        let stroke = Stroke::new((step * 0.6).max(1.), ink);
        for i in 0..COLUMNS {
            let x = wave.left() + (i as f32 + 0.5) * step;
            let tall = (level(i).clamp(0., 1.) * wave.height() * 0.5).max(0.5);
            let y = wave.center().y;
            p.vline(x, y - tall..=y + tall, stroke);
        }
    }
    if let Some(at) = playhead.filter(|_| on) {
        let x = wave.left() + wave.width() * at;
        p.vline(x, wave.y_range(), Stroke::new(1.5_f32, PLAYHEAD));
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{verb} {name}"))
}

fn small(ui: &mut Ui, words: &str, ink: Color32) -> Response {
    ui.add(Label::new(RichText::new(words).size(12.).color(ink)).wrap())
}

/// Draws the passages of a reply as one card, with one answer for all of them.
pub(super) fn show(
    ui: &mut Ui,
    (chat, turn): (u64, usize),
    work: &conversations::Work,
    desk: &mut Listening,
    room: &Room,
    (newest, landing): (bool, bool),
) {
    if work.listen.is_empty() {
        return;
    }
    if newest && work.decision.is_none() {
        prepare(ui, (chat, turn), &work.listen, desk, room);
    }
    ui.add_space(4.);
    frame(Color32::from_white_alpha(8), 11, 10)
        .corner_radius(9.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6., 6.);
            for (i, card) in work.listen.iter().enumerate() {
                if i > 0 {
                    ui.add_space(6.);
                }
                ui.push_id(i, |ui| one(ui, (chat, turn, i), card, desk, room));
            }
            ui.add_space(2.);
            answer(ui, work, desk, room, landing);
        });
}

/// Renders the newest cards while it is quiet, so that their waveforms show.
fn prepare(
    ui: &Ui,
    (chat, turn): (u64, usize),
    cards: &[ListenCard],
    desk: &mut Listening,
    room: &Room,
) {
    let (Some(repo), true, None) = (room.repo, desk.quiet, &desk.render) else {
        return;
    };
    let next = cards.iter().enumerate().find_map(|(i, card)| {
        let excerpt = Excerpt::of(card)?;
        (!desk.prepared.contains(&excerpt)).then_some((i, excerpt))
    });
    if let Some((i, excerpt)) = next {
        desk.start((chat, turn, i), excerpt, repo.clone(), false);
        ui.ctx().request_repaint();
    }
}

fn one(ui: &mut Ui, key: CardKey, card: &ListenCard, desk: &mut Listening, room: &Room) {
    let excerpt = Excerpt::of(card);
    let rendered = excerpt.as_ref().and_then(|e| desk.find(e));
    let render = desk.render.as_ref().filter(|r| r.card == key);
    let percent = render.map(|r| r.work.progress.percent());
    let waiting = render.is_some_and(|r| r.wanted);
    let length = (card.to - card.from).max(0.01);
    let playhead = room
        .heard
        .filter(|(playing, _)| *playing == key)
        .map(|(_, beat)| ((beat - card.from) / length).clamp(0., 1.));
    let playing = playhead.is_some();

    let head = format!("{}  ·  {}", bars(room.meter, card.from, card.to), card.name);
    let place = Label::new(title(&head, 13.))
        .truncate()
        .sense(Sense::click());
    if ui
        .add(place)
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{head}\nShow in the arrangement"))
        .clicked()
    {
        desk.wishes.push(Wish::GoTo(card.from, card.to));
    }
    if !card.note.is_empty() {
        small(ui, &card.note, DIM);
    }

    let trouble = excerpt.as_ref().and_then(|e| desk.troubles.get(e)).cloned();
    let caption = match (&rendered, percent) {
        (Some(_), _) => None,
        (None, Some(percent)) => Some(format!("Preparing {percent}%")),
        (None, None) if excerpt.is_none() => Some("Not ready".into()),
        (None, None) if trouble.is_some() => Some("Click to try again".into()),
        (None, None) => Some("Click to listen".into()),
    };
    // Both waveforms share a scale, at the matched levels they play at.
    let gain = |h: &Heard| crate::audio::db(h.gain_db);
    let top = rendered.as_ref().map_or(1., |r| {
        let tops = r.heard.iter().map(|h| {
            let top = h.peaks.iter().copied().fold(0_f32, f32::max);
            top * gain(h)
        });
        tops.fold(1e-4_f32, f32::max)
    });
    let mut chosen = None;
    let side = desk.side(key);
    ui.add_enabled_ui(excerpt.is_some(), |ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        for choice in [Side::Before, Side::After] {
            let heard = rendered.as_ref().map(|r| &r.heard[choice as usize]);
            let level = |i: usize| heard.map_or(0., |h| h.peaks[i] * gain(h) / top);
            let on = (playing || waiting) && side == choice;
            let name = card.side_name(choice);
            if row(ui, name, on, playhead, caption.as_deref(), level).clicked() {
                chosen = Some((choice, on));
            }
        }
    });
    if let Some(note) = rendered.as_ref().and_then(|r| r.note.as_deref()) {
        small(ui, note, DIM);
    }
    if let Some(trouble) = trouble {
        small(ui, &trouble, AMBER);
    }

    let Some((choice, on)) = chosen else { return };
    desk.sides.insert(key, choice);
    if playing {
        desk.wishes.push(if on { Wish::Stop } else { Wish::Switch });
    } else if let Some(render) = desk.render.as_mut().filter(|r| r.card == key) {
        // A second press on the version that is about to play calls it off.
        render.wanted = !on;
    } else if let Some(rendered) = rendered {
        desk.wishes.push(Wish::Play(key, rendered));
    } else if let (Some(excerpt), Some(repo)) = (excerpt, room.repo) {
        desk.start(key, excerpt, repo.clone(), true);
        ui.ctx().request_repaint();
    }
}

/// Keep and Discard for the whole edit, what was decided, or why there is no choice.
fn answer(
    ui: &mut Ui,
    work: &conversations::Work,
    desk: &mut Listening,
    room: &Room,
    landing: bool,
) {
    if let Some(decision) = work.decision {
        let (glyph, word, hint) = match decision {
            Decision::Kept => (Icon::Check, "Kept", "This edit stays in the song."),
            Decision::Discarded => (
                Icon::Undo,
                "Discarded",
                "This edit was taken back. Undo or History returns it.",
            ),
        };
        let shown = ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16., 20.), Sense::hover());
            icon(ui.painter(), r.center(), glyph, DIM);
            label(ui, word);
        });
        shown.response.on_hover_text(hint);
        return;
    }
    let why = match standing(work, room.versions, landing) {
        Standing::Open => None,
        Standing::Waiting => Some("Keep and Discard appear once this edit is saved in History."),
        Standing::Missing => {
            Some("This edit is not in this song’s history, so it cannot be discarded here.")
        }
        Standing::Comparison => {
            Some("Only a comparison of versions. Switch between them in History.")
        }
    };
    let turn = match (why, work.checkpoint) {
        (None, Some(turn)) => turn,
        (why, _) => {
            small(ui, why.unwrap_or_default(), DIM);
            return;
        }
    };
    if work.listen.len() > 1 {
        let n = work.listen.len();
        small(ui, &format!("One edit, {n} passages"), DIM);
    }
    ui.add_enabled_ui(room.versions.settling.is_none(), |ui| {
        ui.horizontal(|ui| {
            let size = vec2(((ui.available_width() - 6.) * 0.5).max(60.), 32.);
            let key = |name: &str, glyph, ink| {
                InkButton::new(name.to_owned())
                    .leading(glyph, ink)
                    .min_size(size)
            };
            let keep = ui
                .add(key("Keep", Icon::Check, MINT))
                .on_hover_text("Leaves everything this reply changed in the song.");
            let discard = ui
                .add(key("Discard", Icon::Close, FG))
                .on_hover_text("Takes back everything this reply changed. Your later edits stay.");
            if keep.clicked() || discard.clicked() {
                desk.refusals.remove(&turn);
                desk.decision = Some((turn, keep.clicked()));
            }
        });
    });
    if let Some(why) = desk.refusals.get(&turn) {
        small(ui, why, AMBER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::versions::{Author, Checkpoint};

    fn hash(c: char) -> String {
        c.to_string().repeat(64)
    }
    /// Checkpoints from the newest back, each the child of the next.
    fn versions(rows: &[(char, Option<u64>)]) -> Timeline {
        let mut v = Timeline::default();
        for (i, (c, turn)) in rows.iter().enumerate() {
            let parent = rows.get(i + 1).map(|(c, _)| hash(*c));
            let author = turn.map_or(Author::Musician, |turn| Author::Producer {
                thread: String::new(),
                model: String::new(),
                title: String::new(),
                turn: format!("{turn:016x}"),
            });
            let checkpoint = Checkpoint {
                parents: parent.into_iter().collect(),
                root: String::new(),
                author,
                summary: format!("Edit {c}"),
                time: String::new(),
            };
            v.rows.push((hash(*c), checkpoint));
        }
        v.status.branches.insert("Main".into(), hash(rows[0].0));
        v
    }
    fn spot(before: Option<&str>, after: Option<&str>) -> ListenSpot {
        ListenSpot {
            name: " Chorus lift ".into(),
            from: 0.,
            to: 4.,
            note: String::new(),
            before: before.map(Into::into),
            after: after.map(Into::into),
        }
    }
    fn refs(card: &ListenCard) -> (Option<&str>, Option<&str>) {
        (card.before_ref.as_deref(), card.after_ref.as_deref())
    }

    #[test]
    fn a_card_waits_for_its_reply_and_then_keeps_both_checkpoints() {
        let mut card = ListenCard::new(spot(None, None), &[]);
        assert_eq!(card.name, "Chorus lift");
        // Only the version before the reply is written so far.
        assert!(!card.pin(Some(7), &versions(&[('a', None)])));
        assert!(Excerpt::of(&card).is_none());
        // The musician edited in the middle of the turn, which split it in two.
        let split = [('d', Some(7)), ('c', None), ('b', Some(7)), ('a', None)];
        assert!(card.pin(Some(7), &versions(&split)));
        let (a, d) = (hash('a'), hash('d'));
        assert_eq!(refs(&card), (Some(a.as_str()), Some(d.as_str())));
        assert!(Excerpt::of(&card).is_some());
        // Later edits do not move it.
        assert!(!card.pin(Some(7), &versions(&[('f', Some(7)), ('e', None)])));
        assert_eq!(refs(&card), (Some(a.as_str()), Some(d.as_str())));
    }

    #[test]
    fn a_card_without_a_change_has_nothing_to_play() {
        let mut card = ListenCard::new(spot(None, None), &[]);
        assert!(!card.pin(None, &versions(&[('b', None), ('a', None)])));
        assert!(Excerpt::of(&card).is_none());
    }

    #[test]
    fn an_alternative_is_compared_with_the_song_it_grew_from() {
        let mut v = versions(&[('b', None), ('a', None)]);
        let staged = ["Sparse".to_owned()];
        let mut card = ListenCard::new(spot(None, Some("Sparse")), &staged);
        assert_eq!(card.side_name(Side::Before), "Before");
        assert_eq!(card.side_name(Side::After), "Sparse");
        assert!(!card.pin(None, &v), "the alternative is not written yet");
        let mut row = v.rows[0].clone();
        row.0 = hash('c');
        row.1.parents = vec![hash('a')];
        v.rows.insert(0, row);
        v.status.branches.insert("Sparse".into(), hash('c'));
        assert!(card.pin(None, &v));
        let (a, c) = (hash('a'), hash('c'));
        assert_eq!(refs(&card), (Some(a.as_str()), Some(c.as_str())));
        // An older version is compared with the song as it is.
        let mut old = ListenCard::new(spot(None, Some("Sparse")), &[]);
        assert!(old.pin(None, &v));
        let b = hash('b');
        assert_eq!(refs(&old), (Some(b.as_str()), Some(c.as_str())));
    }

    #[test]
    fn cards_and_ratings_from_older_chats_survive_saving() -> Result<()> {
        let old = r#"{"rows":[],"steps":[],"summary":null,"checkpoint":7,"listen":[
            {"name":"Riff","from":0.0,"to":8.0,"verdict":"after","why":"Fuller","sent":false},
            {"name":"Fill","from":8.0,"to":16.0,"verdict":"same","sent":true}]}"#;
        let mut work: conversations::Work = serde_json::from_str(old)?;
        assert_eq!(work.decision, None, "a rating is no decision");
        assert_eq!(work.listen[0].verdict, Some(Verdict::After));
        work.decision = Some(Decision::Kept);
        let back: conversations::Work = serde_json::from_str(&serde_json::to_string(&work)?)?;
        assert_eq!(back.listen, work.listen);
        assert_eq!(back.decision, Some(Decision::Kept));
        back.listen.iter().try_for_each(ListenCard::validate)?;
        for (from, to) in [(4., 4.), (-1., 4.), (f32::NAN, 4.), (0., 9999.)] {
            let bad = ListenCard {
                from,
                to,
                ..Default::default()
            };
            assert!(bad.validate().is_err());
        }
        Ok(())
    }

    #[test]
    fn only_an_edit_in_this_history_can_be_kept_or_discarded() {
        let card = |after: Option<char>| ListenCard {
            after_ref: after.map(hash),
            ..ListenCard::new(spot(None, None), &[])
        };
        let work = |checkpoint, after: &[Option<char>]| conversations::Work {
            checkpoint,
            listen: after.iter().map(|a| card(*a)).collect(),
            ..Default::default()
        };
        let v = versions(&[('b', Some(7)), ('a', None)]);
        let check = |w: &conversations::Work, landing| standing(w, &v, landing);
        assert_eq!(check(&work(Some(7), &[Some('b')]), false), Standing::Open);
        assert_eq!(check(&work(Some(7), &[None]), false), Standing::Open);
        // One card about the edit is enough. The rest may show other versions.
        let mixed = work(Some(7), &[Some('a'), Some('b')]);
        assert_eq!(check(&mixed, false), Standing::Open);
        let other = work(Some(7), &[Some('a')]);
        assert_eq!(check(&other, false), Standing::Comparison);
        assert_eq!(
            check(&work(Some(9), &[Some('b')]), false),
            Standing::Missing
        );
        assert_eq!(check(&work(Some(9), &[None]), false), Standing::Waiting);
        assert_eq!(check(&work(None, &[None]), true), Standing::Waiting);
        assert_eq!(check(&work(None, &[None]), false), Standing::Comparison);
    }

    #[test]
    fn both_sides_loop_over_the_same_beats_at_one_loudness() -> Result<()> {
        let after = Project::demo();
        let mut before = after.clone();
        before.master_db -= 9.;
        before.bpm = after.bpm * 0.75;
        let r = render_pair(&before, &after, 4., 8., &Progress::default())?;
        assert_eq!(r.heard[0].gain_db, 0.);
        assert!(r.heard[1].gain_db < -5.);
        assert!(r.note.is_some());
        let [a, b] = [Side::Before, Side::After].map(|side| r.song(side));
        assert!((a.bpm - before.bpm).abs() < 0.1 && (b.bpm - after.bpm).abs() < 0.1);
        assert_eq!(a.tracks[0].id.0, b.tracks[0].id.0);
        for song in [&a, &b] {
            song.validate()?;
            let clip = &song.tracks[0].clips[0];
            assert_eq!((clip.start, clip.end()), (4., 8.));
            assert_eq!(clip.id.0, a.tracks[0].clips[0].id.0);
            let sound = &song.samples[0];
            let seconds = sound.frames.len() as f64 / f64::from(sound.rate);
            assert!((seconds - song.clock().span(4., 8.)).abs() < 0.001);
            assert!(sound.frames.iter().flatten().any(|v| v.abs() > 0.001));
            assert_eq!(sound.frames[0], [0.; 2]);
        }
        // Rendering the audition must not color the mix or pan it twice.
        for (song, side) in [(&a, 0), (&b, 1)] {
            let played = excerpt(song, 4., 8., Progress::default().part(0., 1.))?;
            let gain = crate::audio::db(r.heard[side].gain_db);
            let edge = EXPORT_RATE as usize / 300;
            let err = played[edge..played.len() - edge]
                .iter()
                .flatten()
                .zip(song.samples[0].frames[edge..].iter().flatten())
                .map(|(x, y)| (x - y * gain).abs())
                .fold(0_f32, f32::max);
            assert!(err < 0.0001, "audition error {err}");
        }
        Ok(())
    }

    #[test]
    fn a_comparison_renders_from_the_songs_history() -> Result<()> {
        let ctx = Context::default();
        let old = Project::demo();
        let mut new = old.clone();
        new.master_db -= 6.;
        let mut history = Timeline::default();
        history.edit(&old, &new, None);
        let repo = history.repo();
        crate::versions::drain();
        history.poll(&ctx, true)?;
        let mut card = ListenCard::new(spot(Some("HEAD~1"), Some("HEAD")), &[]);
        assert!(card.pin(None, &history));
        let mut desk = Listening::default();
        let excerpt = Excerpt::of(&card).unwrap();
        let wait = |desk: &mut Listening| {
            for _ in 0..60_000 {
                let ready = desk.poll(&ctx);
                if ready.is_some() || desk.render.is_none() {
                    return ready;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("the comparison never ended");
        };
        desk.start((1, 0, 0), excerpt.clone(), repo.clone(), true);
        let (key, rendered) = wait(&mut desk).expect("a finished comparison");
        assert_eq!(key, (1, 0, 0));
        assert!(rendered.heard[0].gain_db < -3. && rendered.heard[1].gain_db == 0.);
        assert!(desk.find(&excerpt).is_some());
        // A checkpoint that history let go of says so and does not play.
        let gone = Excerpt {
            before: hash('0'),
            ..excerpt.clone()
        };
        desk.start((1, 0, 0), gone.clone(), repo.clone(), true);
        assert!(wait(&mut desk).is_none());
        assert!(desk.troubles[&gone].contains("no longer in the song's history"));
        // Stop while loading leaves the waveform cached without starting playback.
        desk.kept.clear();
        desk.start((1, 0, 0), excerpt.clone(), repo.clone(), true);
        desk.stop_pending();
        assert!(wait(&mut desk).is_none());
        assert!(desk.find(&excerpt).is_some());
        // Preparing a waveform makes no sound.
        desk.kept.clear();
        desk.start((1, 0, 0), excerpt.clone(), repo, false);
        assert!(wait(&mut desk).is_none());
        assert!(desk.find(&excerpt).is_some() && !desk.troubles.contains_key(&excerpt));
        Ok(())
    }

    #[test]
    fn a_cancelled_comparison_stops() {
        let progress = Progress::default();
        progress.cancel();
        let song = Project::demo();
        assert!(render_pair(&song, &song, 0., 4., &progress).is_err());
    }

    /// Draws the cards of one turn and presses the middle of a caption, if any.
    fn draw(
        ctx: &Context,
        work: &conversations::Work,
        desk: &mut Listening,
        versions: &Timeline,
        heard: Option<(CardKey, f32)>,
        press: Option<&str>,
    ) -> Vec<String> {
        let meter = MeterMap::default();
        let mut run = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 700.))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let room = Room {
                        meter: &meter,
                        repo: None,
                        versions,
                        heard,
                    };
                    show(ui, (1, 0), work, desk, &room, (true, false));
                });
            })
        };
        let words = |out: &FullOutput| -> Vec<(String, Rect)> {
            let texts = out.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => None,
            });
            texts.collect()
        };
        run(vec![]);
        let mut out = words(&run(vec![]));
        if let Some(caption) = press {
            let hit = out.iter().find(|(s, _)| s == caption);
            let pos = hit.unwrap_or_else(|| panic!("no {caption}")).1.center();
            for pressed in [true, false] {
                run(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            // Away again, so that no tooltip is among the words.
            run(vec![Event::PointerGone]);
            out = words(&run(vec![]));
        }
        for (s, r) in &out {
            assert!(r.right() <= 300., "{s} is cut off");
        }
        out.into_iter().map(|(s, _)| s).collect()
    }
    /// An applied edit with this many passages, and the history it is in.
    fn edit(passages: usize) -> (conversations::Work, Timeline) {
        let mut card = ListenCard::new(spot(None, None), &[]);
        card.before_ref = Some(hash('a'));
        card.after_ref = Some(hash('b'));
        let work = conversations::Work {
            checkpoint: Some(7),
            listen: vec![card; passages],
            ..Default::default()
        };
        (work, versions(&[('b', Some(7)), ('a', None)]))
    }
    fn count(shown: &[String], what: &str) -> usize {
        shown.iter().filter(|s| *s == what).count()
    }

    #[test]
    fn all_passages_of_an_edit_share_one_answer() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut desk = Listening::default();
        let (mut work, versions) = edit(3);
        work.listen[0].after_label = "A long name for a sparse verse".into();
        let shown = draw(&ctx, &work, &mut desk, &versions, None, None);
        assert_eq!((count(&shown, "Keep"), count(&shown, "Discard")), (1, 1));
        assert_eq!(count(&shown, "Before"), 3);
        for gone in ["Play", "Match volume", "Go there", "Better", "Send ratings"] {
            assert_eq!(count(&shown, gone), 0, "{gone}");
        }
        for (caption, keep) in [("Keep", true), ("Discard", false)] {
            desk.refusals.insert(7, "Try again.".into());
            draw(&ctx, &work, &mut desk, &versions, None, Some(caption));
            assert_eq!(desk.decision.take(), Some((7, keep)));
            assert!(desk.refusals.is_empty());
        }
        for (decision, word) in [(Decision::Kept, "Kept"), (Decision::Discarded, "Discarded")] {
            work.decision = Some(decision);
            let shown = draw(&ctx, &work, &mut desk, &versions, None, None);
            assert_eq!(count(&shown, word), 1);
            assert_eq!(count(&shown, "Keep") + count(&shown, "Discard"), 0);
        }
        draw(
            &ctx,
            &work,
            &mut desk,
            &versions,
            None,
            Some("Bar 1  ·  Chorus lift"),
        );
        assert!(matches!(desk.wishes[..], [Wish::GoTo(0., 4.)]));
    }

    #[test]
    fn a_card_without_an_edit_says_so_and_offers_no_answer() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut desk = Listening::default();
        let (mut work, _) = edit(1);
        let elsewhere = Timeline::default();
        let shown = draw(&ctx, &work, &mut desk, &elsewhere, None, None);
        assert!(shown.iter().any(|s| s.starts_with("This edit is not in")));
        assert_eq!(count(&shown, "Keep") + count(&shown, "Discard"), 0);
        work.checkpoint = None;
        work.listen[0].after_ref = None;
        let shown = draw(&ctx, &work, &mut desk, &elsewhere, None, Some("Before"));
        assert!(shown.iter().any(|s| s.starts_with("Only a comparison")));
        assert_eq!(count(&shown, "Keep") + count(&shown, "Discard"), 0);
        assert!(desk.wishes.is_empty() && desk.render.is_none());
    }

    #[test]
    fn a_waveform_plays_switches_and_stops() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut desk = Listening::default();
        let (work, versions) = edit(1);
        let song = Project::demo();
        let rendered = render_pair(&song, &song, 0., 4., &Progress::default()).unwrap();
        let excerpt = Excerpt::of(&work.listen[0]).unwrap();
        desk.kept.push((excerpt, Arc::new(rendered)));
        draw(&ctx, &work, &mut desk, &versions, None, Some("After"));
        let Some(Wish::Play(key, rendered)) = desk.wishes.pop() else {
            panic!("nothing to play");
        };
        assert_eq!((key, desk.side(key)), ((1, 0, 0), Side::After));
        desk.play(key, rendered);
        let after = desk.song().unwrap().1.samples[0].clone();
        let heard = Some((key, 1.));
        draw(&ctx, &work, &mut desk, &versions, heard, Some("Before"));
        assert!(matches!(desk.wishes[..], [Wish::Switch]));
        let before = desk.song().unwrap().1.samples[0].clone();
        assert!(!Arc::ptr_eq(&before, &after));
        desk.wishes.clear();
        draw(&ctx, &work, &mut desk, &versions, heard, Some("Before"));
        assert!(matches!(desk.wishes[..], [Wish::Stop]));
    }
}
