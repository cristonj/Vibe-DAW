//! Passages to compare by ear in a Producer reply. A card names two checkpoints and
//! the beats to hear, never audio. Playing one renders both in the background, loops
//! them at the same place and lets the musician say which is better. Nothing here
//! changes the song. See docs/listening-cards.md.
use super::*;
use crate::{
    audio::EXPORT_RATE,
    dsp::analysis,
    files::Sample,
    model::{Clip, MAX_BEATS, MeterMap, Sound, Track},
    producer::actions::{Action, ListenSpot, MAX_LISTEN_SPOTS},
    versions::{Repo, Timeline},
    work::{Part, Progress, Work},
};
use anyhow::{Context as _, Result, ensure};
use std::{collections::HashMap, sync::Arc};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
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

/// The ratings that were not sent yet as one message, a line for each.
fn feedback(cards: &[ListenCard], meter: &MeterMap) -> Option<String> {
    let mut lines = vec![];
    for c in cards.iter().filter(|c| !c.sent) {
        let choice = match c.verdict {
            None => continue,
            Some(Verdict::Before) => format!("I prefer {}", c.side_name(Side::Before)),
            Some(Verdict::After) => format!("I prefer {}", c.side_name(Side::After)),
            Some(Verdict::Same) => "I hear no difference".into(),
        };
        let mut line = format!("{}, {}: {choice}.", bars(meter, c.from, c.to), c.name);
        let why = c.why.trim();
        if !why.is_empty() {
            line.push(' ');
            line.push_str(why);
            if !why.ends_with(['.', '!', '?']) {
                line.push('.');
            }
        }
        lines.push(line);
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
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
    fn song(&self, side: Side, matched: bool) -> Project {
        let h = &self.heard[side as usize];
        let mut song = self.song.clone();
        song.bpm = h.bpm;
        song.samples = vec![h.sample.clone()];
        song.tracks[0].volume_db = if matched { h.gain_db } else { 0. };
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

/// What a card plays, apart from its words and rating.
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
}
impl Drop for Render {
    fn drop(&mut self) {
        self.work.progress.cancel();
    }
}

/// What a card asks the studio for.
pub(crate) enum Wish {
    Play(CardKey, Arc<Rendered>),
    /// The card that plays has another side or level now.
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
    sides: HashMap<CardKey, Side>,
    playing: Option<(CardKey, Arc<Rendered>)>,
    /// Play each version as loud as it is in the song.
    unmatched: bool,
    /// Grows with each rating, so that the thread is saved.
    pub(super) edits: u64,
    pub(super) wishes: Vec<Wish>,
    /// A turn's ratings on their way to Producer.
    pub(super) ratings: Option<(usize, String)>,
}
impl Listening {
    pub(super) fn cancel(&mut self) {
        self.render = None;
    }
    fn side(&self, card: CardKey) -> Side {
        self.sides.get(&card).copied().unwrap_or_default()
    }
    fn find(&self, excerpt: &Excerpt) -> Option<Arc<Rendered>> {
        let mut kept = self.kept.iter();
        kept.find(|(e, _)| e == excerpt).map(|(_, r)| r.clone())
    }
    fn start(&mut self, card: CardKey, excerpt: Excerpt, repo: Repo) {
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
        });
    }
    /// A card whose sound just became ready.
    pub(crate) fn poll(&mut self, ctx: &Context) -> Option<(CardKey, Arc<Rendered>)> {
        let render = self.render.as_ref()?;
        let Some(result) = render.work.poll() else {
            ctx.request_repaint_after(Duration::from_millis(60));
            return None;
        };
        let (card, excerpt) = (render.card, render.excerpt.clone());
        self.render = None;
        match result {
            Ok(rendered) => {
                let rendered = Arc::new(rendered);
                if self.kept.len() >= KEPT {
                    self.kept.remove(0);
                }
                self.kept.push((excerpt, rendered.clone()));
                Some((card, rendered))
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
        Some((*card, rendered.song(self.side(*card), !self.unmatched)))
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
    /// Sends ratings as a message and leaves the draft in the composer alone.
    pub(super) fn send_ratings(&mut self, turn: usize, request: Request) {
        if self.pinned() || self.connection.is_none() {
            return;
        }
        let draft = std::mem::replace(&mut self.prompt, request.prompt.clone());
        let audio = self.audio;
        self.request(request);
        self.prompt = draft;
        self.audio = audio;
        if !self.sending {
            return;
        }
        if let Some(turn) = self.history.get_mut(turn) {
            let cards = turn.work.listen.iter_mut();
            for card in cards.filter(|c| c.verdict.is_some()) {
                card.sent = true;
            }
        }
        self.listening.edits += 1;
    }
}

/// What the cards of a reply need to know about the studio.
pub(super) struct Room<'a> {
    pub meter: &'a MeterMap,
    pub repo: Option<&'a Repo>,
    /// The card that plays and the beat it is at.
    pub heard: Option<(CardKey, f32)>,
    pub can_send: bool,
}

fn short(name: &str) -> String {
    const MOST: usize = 20;
    if name.chars().count() <= MOST {
        return name.into();
    }
    let mut cut: String = name.chars().take(MOST - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut + "…"
}

/// One side of a card: its name over its waveform. Choosing it plays it.
fn tile(
    ui: &mut Ui,
    name: &str,
    width: f32,
    on: bool,
    playhead: Option<f32>,
    level: impl Fn(usize) -> f32,
) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(width, 48.), Sense::click());
    hit.widget_info(|| {
        let what = format!("Listen to {name}");
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, what)
    });
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let lit = on || hit.hovered();
    p.rect_filled(r, 6., if lit { RAISED } else { BASE });
    let edge = if on || hit.has_focus() {
        ACCENT
    } else {
        BORDER
    };
    p.rect_stroke(r, 6., Stroke::new(1_f32, edge), StrokeKind::Inside);
    let ink = if on { FG } else { DIM };
    let at = r.left_top() + vec2(8., 11.);
    text(&p, at, Align2::LEFT_CENTER, short(name), 12., ink);
    let wave = Rect::from_min_max(r.min + vec2(8., 21.), r.max - vec2(8., 5.));
    let step = wave.width() / COLUMNS as f32;
    let ink = if on { MINT } else { DIM.gamma_multiply(0.6) };
    for i in 0..COLUMNS {
        let x = wave.left() + (i as f32 + 0.5) * step;
        let tall = (level(i).clamp(0., 1.) * wave.height() * 0.5).max(0.5);
        let y = wave.center().y;
        p.vline(x, y - tall..=y + tall, Stroke::new(1_f32, ink));
    }
    if let Some(at) = playhead.filter(|_| on) {
        let x = wave.left() + wave.width() * at;
        p.vline(x, wave.y_range(), Stroke::new(1.5_f32, PLAYHEAD));
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name)
}

/// Draws the passages a reply offers for comparison.
pub(super) fn show(
    ui: &mut Ui,
    (chat, turn): (u64, usize),
    cards: &mut [ListenCard],
    desk: &mut Listening,
    room: &Room,
) {
    for (i, card) in cards.iter_mut().enumerate() {
        ui.add_space(4.);
        ui.push_id(i, |ui| {
            frame(Color32::from_white_alpha(8), 11, 10)
                .corner_radius(9.)
                .show(ui, |ui| one(ui, (chat, turn, i), card, desk, room));
        });
    }
    if cards.iter().any(|c| c.verdict.is_some() && !c.sent) {
        ui.add_space(4.);
        let key = InkButton::new("Send ratings").leading(Icon::Send, FG);
        if ui
            .add_enabled(room.can_send, key)
            .on_hover_text("Tells Producer what you chose, as a message in this thread.")
            .on_disabled_hover_text("Sign in, and wait until Producer is done.")
            .clicked()
        {
            desk.ratings = feedback(cards, room.meter).map(|text| (turn, text));
        }
    }
}

fn one(ui: &mut Ui, key: CardKey, card: &mut ListenCard, desk: &mut Listening, room: &Room) {
    ui.set_width(ui.available_width());
    ui.spacing_mut().item_spacing = vec2(6., 6.);
    let excerpt = Excerpt::of(card);
    let rendered = excerpt.as_ref().and_then(|e| desk.find(e));
    let render = desk.render.as_ref().filter(|r| r.card == key);
    let percent = render.map(|r| r.work.progress.percent());
    let length = (card.to - card.from).max(0.01);
    let playhead = room
        .heard
        .filter(|(playing, _)| *playing == key)
        .map(|(_, beat)| ((beat - card.from) / length).clamp(0., 1.));
    let playing = playhead.is_some();

    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .ink_small_button("Go there")
                .on_hover_text("Selects this passage in the arrangement.")
                .clicked()
            {
                desk.wishes.push(Wish::GoTo(card.from, card.to));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let place = bars(room.meter, card.from, card.to);
                let head = format!("{place}  ·  {}", card.name);
                ui.add(Label::new(title(&head, 13.)).truncate())
                    .on_hover_text(head);
            });
        });
    });
    let small = |words: &str, ink| Label::new(RichText::new(words).size(12.).color(ink)).wrap();
    if !card.note.is_empty() {
        ui.add(small(&card.note, DIM));
    }

    let mut start = false;
    ui.add_enabled_ui(excerpt.is_some(), |ui| {
        let width = ((ui.available_width() - 6.) * 0.5).max(60.);
        let side = desk.side(key);
        // Both waveforms share a scale, at the levels they play at.
        let gain = |h: &Heard| {
            let db = if desk.unmatched { 0. } else { h.gain_db };
            crate::audio::db(db)
        };
        let top = rendered.as_ref().map_or(1., |r| {
            let tops = r.heard.iter().map(|h| {
                let top = h.peaks.iter().copied().fold(0_f32, f32::max);
                top * gain(h)
            });
            tops.fold(1e-4_f32, f32::max)
        });
        let mut chosen = None;
        ui.horizontal(|ui| {
            for choice in [Side::Before, Side::After] {
                let heard = rendered.as_ref().map(|r| &r.heard[choice as usize]);
                let level = |i: usize| heard.map_or(0., |h| h.peaks[i] * gain(h) / top);
                let name = card.side_name(choice);
                if tile(ui, name, width, side == choice, playhead, level).clicked() {
                    chosen = Some(choice);
                }
            }
        });
        if let Some(choice) = chosen {
            desk.sides.insert(key, choice);
            if playing {
                desk.wishes.push(Wish::Switch);
            } else {
                start = true;
            }
        }
        ui.horizontal(|ui| {
            if let Some(percent) = percent {
                ui.add(Spinner::new().size(14.));
                label(ui, &format!("{percent}%"));
            } else {
                let (glyph, name, ink) = if playing {
                    (Icon::Stop, "Stop", FG)
                } else {
                    (Icon::Play, "Play", MINT)
                };
                let hint = "Loops this passage. Switch sides while it plays.";
                if control(ui, glyph, name, hint, RAISED, ink).clicked() {
                    if playing {
                        desk.wishes.push(Wish::Stop);
                    } else {
                        start = true;
                    }
                }
            }
            if ui
                .ink_selectable(!desk.unmatched, "Match volume")
                .on_hover_text("Plays both equally loud, so the louder one does not win by that.")
                .clicked()
            {
                desk.unmatched = !desk.unmatched;
                desk.wishes.push(Wish::Switch);
            }
        });
    });
    if let Some(note) = rendered.as_ref().and_then(|r| r.note.as_deref()) {
        ui.add(small(note, DIM));
    }
    match &excerpt {
        None => {
            let words = "Plays once both versions are in this song's history.";
            ui.add(small(words, DIM));
        }
        Some(excerpt) => {
            if let Some(trouble) = desk.troubles.get(excerpt) {
                ui.add(small(trouble, AMBER));
            }
        }
    }
    // A press while the sound is still being made only changes the side.
    if start && percent.is_none() {
        if let Some(rendered) = rendered {
            desk.wishes.push(Wish::Play(key, rendered));
        } else if let (Some(excerpt), Some(repo)) = (excerpt, room.repo) {
            desk.start(key, excerpt, repo.clone());
            ui.ctx().request_repaint();
        }
    }

    ui.horizontal_wrapped(|ui| {
        label(ui, "Better");
        let names = [
            (Verdict::Before, short(card.side_name(Side::Before))),
            (Verdict::After, short(card.side_name(Side::After))),
            (Verdict::Same, "No difference".into()),
        ];
        for (verdict, name) in names {
            let on = card.verdict == Some(verdict);
            if ui.ink_selectable(on, name).clicked() {
                card.verdict = (!on).then_some(verdict);
                card.sent = false;
                desk.edits += 1;
            }
        }
        if card.sent {
            label(ui, "Sent");
        }
    });
    if card.verdict.is_some() {
        let why = TextEdit::singleline(&mut card.why)
            .id_salt("why")
            .hint_text("Why? (optional)")
            .desired_width(f32::INFINITY)
            .char_limit(MAX_WHY);
        if ui.add(input_box(why, false)).changed() {
            card.sent = false;
            desk.edits += 1;
        }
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
    fn only_new_ratings_are_sent_and_cards_survive_saving() -> Result<()> {
        let rated = |name: &str, from, verdict, why: &str| ListenCard {
            name: name.into(),
            from,
            to: from + 8.,
            verdict,
            why: why.into(),
            ..Default::default()
        };
        let mut cards = [
            rated("Riff", 0., Some(Verdict::After), "Bass is fuller"),
            rated("Breath", 8., Some(Verdict::Before), "Pad is too loud!"),
            rated("Fill", 16., Some(Verdict::Same), ""),
            rated("Outro", 24., None, ""),
        ];
        cards[1].before_label = "Main".into();
        let meter = MeterMap::default();
        assert_eq!(
            feedback(&cards, &meter).unwrap(),
            "Bars 1–2, Riff: I prefer After. Bass is fuller.\n\
             Bars 3–4, Breath: I prefer Main. Pad is too loud!\n\
             Bars 5–6, Fill: I hear no difference."
        );
        for c in &mut cards[1..] {
            c.sent = true;
        }
        assert_eq!(feedback(&cards, &meter).unwrap().lines().count(), 1);
        cards[0].sent = true;
        assert!(feedback(&cards, &meter).is_none());
        let back: Vec<ListenCard> = serde_json::from_str(&serde_json::to_string(&cards)?)?;
        assert_eq!(back, cards);
        back.iter().try_for_each(ListenCard::validate)?;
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
    fn both_sides_loop_over_the_same_beats_at_one_loudness() -> Result<()> {
        let after = Project::demo();
        let mut before = after.clone();
        before.master_db -= 9.;
        before.bpm = after.bpm * 0.75;
        let r = render_pair(&before, &after, 4., 8., &Progress::default())?;
        assert_eq!(r.heard[0].gain_db, 0.);
        assert!(r.heard[1].gain_db < -5.);
        assert!(r.note.is_some());
        let [a, b] = [Side::Before, Side::After].map(|side| r.song(side, true));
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
        assert_eq!(r.song(Side::After, false).tracks[0].volume_db, 0.);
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
        desk.start((1, 0, 0), excerpt.clone(), repo.clone());
        let (key, rendered) = wait(&mut desk).expect("a finished comparison");
        assert_eq!(key, (1, 0, 0));
        assert!(rendered.heard[0].gain_db < -3. && rendered.heard[1].gain_db == 0.);
        assert!(desk.find(&excerpt).is_some());
        // A checkpoint that history let go of says so and does not play.
        let gone = Excerpt {
            before: hash('0'),
            ..excerpt
        };
        desk.start((1, 0, 0), gone.clone(), repo);
        assert!(wait(&mut desk).is_none());
        assert!(desk.troubles[&gone].contains("no longer in the song's history"));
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
        cards: &mut [ListenCard],
        desk: &mut Listening,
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
                        heard: None,
                        can_send: true,
                    };
                    show(ui, (1, 0), cards, desk, &room);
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
            // The rating keys come after the tiles with the same names.
            let hit = out.iter().rfind(|(s, _)| s == caption);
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
            out = words(&run(vec![]));
        }
        for (s, r) in &out {
            assert!(r.right() <= 300., "{s} is cut off");
        }
        out.into_iter().map(|(s, _)| s).collect()
    }

    #[test]
    fn a_card_is_rated_in_a_narrow_panel() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut desk = Listening::default();
        let mut cards = [ListenCard {
            after_label: "A long name for a sparse verse".into(),
            ..ListenCard::new(spot(None, None), &[])
        }];
        let shown = draw(&ctx, &mut cards, &mut desk, None);
        assert!(shown.iter().any(|s| s.starts_with("Plays once both")));
        assert!(!shown.iter().any(|s| s == "Send ratings"));
        // Without its checkpoints a card cannot play, but it can be rated.
        draw(&ctx, &mut cards, &mut desk, Some("Play"));
        assert!(desk.wishes.is_empty() && desk.render.is_none());
        draw(&ctx, &mut cards, &mut desk, Some("Before"));
        assert_eq!(cards[0].verdict, Some(Verdict::Before));
        assert_eq!(desk.edits, 1);
        draw(&ctx, &mut cards, &mut desk, Some("Send ratings"));
        let (turn, text) = desk.ratings.take().unwrap();
        assert_eq!(turn, 0);
        assert_eq!(text, "Bar 1, Chorus lift: I prefer Before.");
        assert!(!cards[0].sent, "only once the message is on its way");
        draw(&ctx, &mut cards, &mut desk, Some("Before"));
        assert!(cards[0].verdict.is_none());
        draw(&ctx, &mut cards, &mut desk, Some("Go there"));
        assert!(matches!(desk.wishes[..], [Wish::GoTo(0., 4.)]));
    }

    #[test]
    fn a_ready_card_plays_and_switches_sides() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut desk = Listening::default();
        let mut card = ListenCard::new(spot(None, None), &[]);
        card.before_ref = Some(hash('a'));
        card.after_ref = Some(hash('b'));
        let song = Project::demo();
        let rendered = render_pair(&song, &song, 0., 4., &Progress::default()).unwrap();
        let excerpt = Excerpt::of(&card).unwrap();
        desk.kept.push((excerpt, Arc::new(rendered)));
        let mut cards = [card];
        draw(&ctx, &mut cards, &mut desk, Some("Play"));
        let Some(Wish::Play(key, rendered)) = desk.wishes.pop() else {
            panic!("nothing to play");
        };
        assert_eq!(key, (1, 0, 0));
        desk.play(key, rendered);
        let before = desk.song().unwrap().1.samples[0].clone();
        desk.sides.insert(key, Side::After);
        let after = desk.song().unwrap().1.samples[0].clone();
        assert!(!Arc::ptr_eq(&before, &after));
    }
}
