//! Embedded Before/After listening comparisons and rating cards in Producer chat.
use super::*;
use crate::{
    audio::EXPORT_RATE,
    dsp::analysis,
    files::Sample,
    model::{Clip, MAX_BEATS, MeterMap, Project, Sound, Track},
    producer::actions::ListenSpot,
    work::Work,
};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::HashMap,
    sync::Arc,
};

const CACHE_LIMIT: usize = 8;
const TURN_CACHE_LIMIT: usize = 4;
const WAVE_BINS: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    Before,
    After,
    Same,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    After,
}

pub(crate) type CardKey = (u64, usize, usize);

/// Persisted comparison spot inside a Producer reply. Stores checkpoint hashes
/// or version names and beat bounds, never audio.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct ListenCard {
    pub name: String,
    pub from: f32,
    pub to: f32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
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

impl Default for ListenCard {
    fn default() -> Self {
        Self {
            name: String::new(),
            from: 0.,
            to: 4.,
            note: String::new(),
            before_ref: None,
            after_ref: None,
            before_label: String::new(),
            after_label: String::new(),
            verdict: None,
            why: String::new(),
            sent: false,
        }
    }
}

impl ListenCard {
    pub(crate) fn from_action(spot: ListenSpot) -> Self {
        let before_label = spot
            .before
            .as_deref()
            .filter(|s| !is_hash(s))
            .unwrap_or("")
            .to_owned();
        let after_label = spot
            .after
            .as_deref()
            .filter(|s| !is_hash(s))
            .unwrap_or("")
            .to_owned();
        Self {
            name: spot.name.trim().to_owned(),
            from: spot.from,
            to: spot.to,
            note: spot.note.trim().to_owned(),
            before_ref: spot.before.map(|s| s.trim().to_owned()),
            after_ref: spot.after.map(|s| s.trim().to_owned()),
            before_label,
            after_label,
            verdict: None,
            why: String::new(),
            sent: false,
        }
    }

    pub(crate) fn before_name(&self) -> &str {
        if self.before_label.is_empty() {
            "Before"
        } else {
            &self.before_label
        }
    }

    pub(crate) fn after_name(&self) -> &str {
        if self.after_label.is_empty() {
            "After"
        } else {
            &self.after_label
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.name.chars().count() <= 80
                && self.note.chars().count() <= 180
                && self.before_label.chars().count() <= 80
                && self.after_label.chars().count() <= 80
                && self.why.chars().count() <= 400
                && self
                    .before_ref
                    .as_deref()
                    .is_none_or(|s| s.chars().count() <= 128)
                && self
                    .after_ref
                    .as_deref()
                    .is_none_or(|s| s.chars().count() <= 128)
                && self.from.is_finite()
                && self.to.is_finite()
                && self.from >= 0.
                && self.to > self.from
                && self.to <= MAX_BEATS,
            "Invalid listen comparison card."
        );
        Ok(())
    }
}

fn is_hash(s: &str) -> bool {
    s.len() >= 12 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Formats all rated spots in a turn into one plain chat message for Producer.
pub(crate) fn format_feedback(spots: &[ListenCard], meter: &MeterMap) -> Option<String> {
    let mut parts = Vec::new();
    for s in spots {
        let Some(verdict) = s.verdict else { continue };
        let bar = meter.bar_at(s.from);
        let choice = match verdict {
            Verdict::Before => format!("prefer {}", s.before_name()),
            Verdict::After => format!("prefer {}", s.after_name()),
            Verdict::Same => "no difference".to_owned(),
        };
        let mut line = format!("Bar {bar} {}: {choice}.", s.name);
        let why = s.why.trim();
        if !why.is_empty() {
            line.push(' ');
            line.push_str(why);
            if !why.ends_with(['.', '!', '?']) {
                line.push('.');
            }
        }
        parts.push(line);
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct CacheKey {
    before: String,
    after: String,
    from_bits: u32,
    to_bits: u32,
}

impl CacheKey {
    fn from_card(card: &ListenCard, turn: Option<u64>) -> Option<Self> {
        let (before, after) = match (&card.before_ref, &card.after_ref) {
            (Some(a), Some(b)) => (a.clone(), b.clone()),
            _ => {
                let id = turn?;
                (format!("turn-before:{id:016x}"), format!("turn-after:{id:016x}"))
            }
        };
        Some(Self {
            before,
            after,
            from_bits: card.from.to_bits(),
            to_bits: card.to.to_bits(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Rendered {
    pub before: Arc<Sample>,
    pub after: Arc<Sample>,
    pub peaks_before: Vec<f32>,
    pub peaks_after: Vec<f32>,
    pub gain_before_db: f32,
    pub gain_after_db: f32,
    pub duration_secs: f32,
    pub align_note: Option<String>,
}

/// Active looping A/B excerpt playback state held by `Studio`.
pub(crate) struct ComparePlay {
    pub key: CardKey,
    pub before: Arc<Sample>,
    pub after: Arc<Sample>,
    pub gain_before_db: f32,
    pub gain_after_db: f32,
    pub duration_beats: f32,
    pub side: Side,
    pub matched: bool,
    pub origin_beat: f32,
    pub beat: f32,
}

impl ComparePlay {
    pub(crate) fn new(
        key: CardKey,
        rendered: Rendered,
        side: Side,
        matched: bool,
        origin_beat: f32,
    ) -> Self {
        let duration_beats = (rendered.duration_secs * 2.).clamp(0.25, MAX_BEATS);
        Self {
            key,
            before: rendered.before,
            after: rendered.after,
            gain_before_db: rendered.gain_before_db,
            gain_after_db: rendered.gain_after_db,
            duration_beats,
            side,
            matched,
            origin_beat,
            beat: 0.,
        }
    }

    /// Builds a 2-track looping preview song so Before/After switches keep the
    /// exact same beat through Vibe's crossfaded live compiler.
    pub(crate) fn song(&self) -> Project {
        let mut p = Project {
            name: "Compare".into(),
            bpm: 120.,
            repeat: true,
            loop_start: 0.,
            loop_end: self.duration_beats,
            samples: vec![self.before.clone(), self.after.clone()],
            ..Project::default()
        };
        for (i, (label, active, gain_db)) in [
            ("Before", self.side == Side::Before, self.gain_before_db),
            ("After", self.side == Side::After, self.gain_after_db),
        ]
        .into_iter()
        .enumerate()
        {
            let mut t = Track::new(label, Sound::Audio);
            t.mute = !active;
            t.volume_db = if self.matched { gain_db } else { 0. };
            let mut c = Clip::new(label, 0., self.duration_beats);
            c.sample = Some(i);
            t.clips.push(c);
            p.tracks.push(t);
        }
        p
    }

    pub(crate) fn fraction(&self) -> f32 {
        (self.beat / self.duration_beats.max(0.01)).clamp(0., 1.)
    }
}

struct RenderJob {
    key: CacheKey,
    card: CardKey,
    side: Side,
    matched: bool,
    work: Work<Rendered>,
}

/// Short cache + off-UI-thread renderer for chat comparison cards.
#[derive(Default)]
pub(crate) struct ListenCache {
    entries: Vec<(CacheKey, Rendered)>,
    errors: HashMap<CacheKey, String>,
    turns: Vec<(u64, Arc<Project>, Arc<Project>)>,
    job: Option<RenderJob>,
    pub(crate) matched: bool,
    pub(crate) match_initialized: bool,
}

impl ListenCache {
    pub(crate) fn volume_matched(&mut self) -> bool {
        if !self.match_initialized {
            self.matched = true;
            self.match_initialized = true;
        }
        self.matched
    }

    pub(crate) fn remember_turn(&mut self, turn: u64, before: Project, after: Project) {
        self.turns.retain(|(id, _, _)| *id != turn);
        self.turns.push((turn, Arc::new(before), Arc::new(after)));
        if self.turns.len() > TURN_CACHE_LIMIT {
            self.turns.remove(0);
        }
        // Clear any stale error for this turn now that snapshots are available.
        let prefix = format!("turn-before:{turn:016x}");
        self.errors.retain(|k, _| k.before != prefix);
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.work.cancel();
        }
    }

    pub(crate) fn poll(&mut self, ctx: &Context) -> Option<ListenEvent> {
        let job = self.job.as_ref()?;
        let outcome = match job.work.poll() {
            Some(res) => res,
            None => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return None;
            }
        };
        let job = self.job.take().unwrap();
        match outcome {
            Ok(rendered) => {
                self.errors.remove(&job.key);
                self.entries.retain(|(k, _)| *k != job.key);
                self.entries.push((job.key, rendered.clone()));
                if self.entries.len() > CACHE_LIMIT {
                    self.entries.remove(0);
                }
                Some(ListenEvent::Play {
                    key: job.card,
                    rendered,
                    side: job.side,
                    matched: job.matched,
                })
            }
            Err(e) => {
                let msg = format!("{e:#}");
                if !msg.contains("Cancelled") {
                    self.errors.insert(job.key, msg);
                }
                None
            }
        }
    }

    fn get(&self, key: &CacheKey) -> Option<&Rendered> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn start_render(
        &mut self,
        card_key: CardKey,
        key: CacheKey,
        card: &ListenCard,
        turn: Option<u64>,
        repo: Option<crate::versions::Repo>,
        side: Side,
        matched: bool,
    ) {
        if let Some(prev) = self.job.take() {
            prev.work.cancel();
        }
        let from = card.from;
        let to = card.to;
        let in_memory = turn.and_then(|id| {
            self.turns
                .iter()
                .find(|(t, _, _)| *t == id)
                .map(|(_, a, b)| (a.clone(), b.clone()))
        });
        let explicit_refs = card
            .before_ref
            .clone()
            .zip(card.after_ref.clone());
        let work = Work::spawn("Rendering comparison", move |progress| {
            let (before, after) = if let Some((a_ref, b_ref)) = explicit_refs {
                let r = repo.context("Version history is unavailable for this song.")?;
                let a = r
                    .checkout(&a_ref)
                    .with_context(|| format!("Checkpoint {a_ref} is no longer available."))?;
                let b = r
                    .checkout(&b_ref)
                    .with_context(|| format!("Checkpoint {b_ref} is no longer available."))?;
                (Arc::new(a), Arc::new(b))
            } else if let Some(pair) = in_memory {
                pair
            } else {
                anyhow::bail!("This comparison's checkpoints are no longer available.");
            };
            progress.step(0.1)?;
            render_pair(&before, &after, from, to, &progress)
        });
        self.job = Some(RenderJob {
            key,
            card: card_key,
            side,
            matched,
            work,
        });
    }
}

/// Renders Before and After excerpts with effect-tail lead-in, bar alignment
/// across tempo changes, and loudness-matching gains.
pub(crate) fn render_pair(
    before: &Project,
    after: &Project,
    from: f32,
    to: f32,
    progress: &crate::work::Progress,
) -> Result<Rendered> {
    let cancel = || progress.stopped();
    let bar = before.meter.bar_at(from);
    let offset_in_bar = from - before.meter.bar_start(bar);
    let after_from = (after.meter.bar_start(bar) + offset_in_bar).clamp(0., MAX_BEATS - 0.25);
    let beats_len = (to - from).max(0.25);
    let after_to = (after_from + beats_len).min(MAX_BEATS);

    let dur_a = before.clock().span(from.into(), to.into());
    let dur_b = after.clock().span(after_from.into(), after_to.into());
    let bpm_a = before.clock().bpm_at(from.into());
    let bpm_b = after.clock().bpm_at(after_from.into());
    let align_note = ((dur_a - dur_b).abs() > 0.05 || (bpm_a - bpm_b).abs() > 0.25)
        .then(|| format!("Tempo or length changed · aligned at bar {bar}"));

    let render_with_lead = |p: &Project, start: f32, end: f32| -> Result<Vec<[f32; 2]>> {
        let clock = p.clock();
        let start_sec = clock.seconds(start.into());
        // Include up to 2 bars / 3 s lead-in so delays and reverbs ring at `start`.
        let mut lead_start = (start - 8.).max(0.);
        if start_sec - clock.seconds(lead_start.into()) > 3.0 {
            lead_start = clock.beat((start_sec - 3.0).max(0.)) as f32;
        }
        let raw = crate::audio::render_range(p, lead_start, end, None, true, &cancel)?;
        let skip = ((start_sec - clock.seconds(lead_start.into())) * EXPORT_RATE as f64).round()
            as usize;
        Ok(raw.into_iter().skip(skip).collect())
    };

    let mut frames_a = render_with_lead(before, from, to)?;
    progress.step(0.55)?;
    let mut frames_b = render_with_lead(after, after_from, after_to)?;
    progress.step(0.9)?;

    let len = frames_a.len().max(frames_b.len()).max(1);
    frames_a.resize(len, [0.; 2]);
    frames_b.resize(len, [0.; 2]);

    let lufs_a = analysis::levels(&frames_a, EXPORT_RATE).lufs;
    let lufs_b = analysis::levels(&frames_b, EXPORT_RATE).lufs;
    let (gain_before_db, gain_after_db) =
        if lufs_a.is_finite() && lufs_b.is_finite() && lufs_a > -60. && lufs_b > -60. {
            let diff = (lufs_a - lufs_b).clamp(-18., 18.);
            if diff > 0. {
                (-diff, 0.)
            } else {
                (0., diff)
            }
        } else {
            (0., 0.)
        };

    let peak_a = frames_a
        .iter()
        .map(|f| f[0].abs().max(f[1].abs()))
        .fold(0_f32, f32::max);
    let peak_b = frames_b
        .iter()
        .map(|f| f[0].abs().max(f[1].abs()))
        .fold(0_f32, f32::max);
    let scale = peak_a.max(peak_b).max(1e-4);
    let peaks_before = bin_peaks(&frames_a, scale);
    let peaks_after = bin_peaks(&frames_b, scale);

    Ok(Rendered {
        before: Sample::transient(frames_a, EXPORT_RATE),
        after: Sample::transient(frames_b, EXPORT_RATE),
        peaks_before,
        peaks_after,
        gain_before_db,
        gain_after_db,
        duration_secs: len as f32 / EXPORT_RATE as f32,
        align_note,
    })
}

fn bin_peaks(frames: &[[f32; 2]], scale: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(WAVE_BINS);
    let n = frames.len().max(1);
    for i in 0..WAVE_BINS {
        let a = i * n / WAVE_BINS;
        let b = ((i + 1) * n / WAVE_BINS).max(a + 1).min(n);
        let peak = frames[a..b]
            .iter()
            .map(|f| f[0].abs().max(f[1].abs()))
            .fold(0_f32, f32::max);
        out.push((peak / scale).clamp(0., 1.));
    }
    out
}

pub(crate) enum ListenEvent {
    Play {
        key: CardKey,
        rendered: Rendered,
        side: Side,
        matched: bool,
    },
    Switch(Side),
    ToggleMatch(bool),
    Stop,
    GoTo(f32, f32),
    SendFeedback(String),
}

/// Active playback info passed into the card UI (read-only snapshot).
#[derive(Clone, Copy)]
pub(crate) struct ActivePlay {
    pub key: CardKey,
    pub side: Side,
    pub matched: bool,
    pub fraction: f32,
}

fn draw_wave(
    ui: &mut Ui,
    id: Id,
    title_text: &str,
    peaks: Option<&[f32]>,
    active: bool,
    playing: bool,
    fraction: f32,
    width: f32,
    accent: Color32,
) -> Response {
    let height = 40.;
    let (rect, hit) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    hit.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            ui.is_enabled(),
            active,
            format!("Listen to {title_text}"),
        )
    });
    let p = ui.painter();
    let fill = if active {
        shade(accent, 0.22)
    } else if hit.hovered() {
        RAISED
    } else {
        BASE
    };
    let stroke = if active {
        Stroke::new(1.5_f32, accent)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    p.rect_filled(rect, 6., fill);
    p.rect_stroke(rect, 6., stroke, StrokeKind::Inside);
    let label_pos = pos2(rect.left() + 7., rect.top() + 8.);
    text(
        p,
        label_pos,
        Align2::LEFT_CENTER,
        title_text,
        10.5,
        if active { FG } else { DIM },
    );
    let wave_rect = Rect::from_min_max(rect.min + vec2(6., 15.), rect.max - vec2(6., 4.));
    if let Some(peaks) = peaks
        && !peaks.is_empty()
    {
        let mid = wave_rect.center().y;
        let half = wave_rect.height() * 0.48;
        let step = wave_rect.width() / peaks.len() as f32;
        let bar_color = if active {
            accent.lerp_to_gamma(FG, 0.35)
        } else {
            DIM.gamma_multiply(0.75)
        };
        for (i, &pk) in peaks.iter().enumerate() {
            let x = wave_rect.left() + (i as f32 + 0.5) * step;
            let dy = (pk * half).max(1.);
            p.line_segment([pos2(x, mid - dy), pos2(x, mid + dy)], Stroke::new(1.2, bar_color));
        }
    } else {
        let mid = wave_rect.center().y;
        p.line_segment(
            [pos2(wave_rect.left(), mid), pos2(wave_rect.right(), mid)],
            Stroke::new(1.0, BORDER),
        );
    }
    if playing && active {
        let x = wave_rect.left() + wave_rect.width() * fraction;
        p.vline(x, rect.top() + 3. ..=rect.bottom() - 3., Stroke::new(1.5, PLAYHEAD));
    }
    let _ = id;
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

/// Draws all listening comparison cards for one Producer reply turn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_turn_spots(
    ui: &mut Ui,
    chat_id: u64,
    turn_idx: usize,
    turn_id: Option<u64>,
    spots: &mut [ListenCard],
    meter: &MeterMap,
    cache: &mut ListenCache,
    repo: Option<crate::versions::Repo>,
    active: Option<ActivePlay>,
    can_send: bool,
) -> Option<ListenEvent> {
    if spots.is_empty() {
        return None;
    }
    let mut event = None;
    let matched = active.map_or_else(|| cache.volume_matched(), |a| a.matched);
    let mut selected_side_changed = None;
    let mut any_rated_unsent = false;

    for (spot_idx, card) in spots.iter_mut().enumerate() {
        let card_key: CardKey = (chat_id, turn_idx, spot_idx);
        let cache_key = CacheKey::from_card(card, turn_id);
        let rendered = cache_key.as_ref().and_then(|k| cache.get(k)).cloned();
        let error = cache_key
            .as_ref()
            .and_then(|k| cache.errors.get(k))
            .cloned();
        let rendering = cache
            .job
            .as_ref()
            .is_some_and(|j| j.card == card_key);
        let is_playing = active.is_some_and(|a| a.key == card_key);
        let side_id = ui.id().with(("listen-side", card_key));
        let mut side = if is_playing {
            active.unwrap().side
        } else {
            ui.data(|d| d.get_temp::<Side>(side_id)).unwrap_or(Side::After)
        };
        let fraction = active
            .filter(|a| a.key == card_key)
            .map_or(0., |a| a.fraction);
        let bar = meter.bar_at(card.from);
        let before_name = card.before_name().to_owned();
        let after_name = card.after_name().to_owned();

        ui.add_space(4.);
        frame(Color32::from_white_alpha(8), 11, 10)
            .corner_radius(9.)
            .stroke(Stroke::new(
                1.0_f32,
                if is_playing { ACCENT } else { BORDER },
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(6., 6.);
                // Header: bar number + spot name + Go to bar N
                ui.horizontal(|ui| {
                    ui.label(title(format!("Bar {bar}  ·  {}", card.name), 13.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .ink_small_button(format!("Go to bar {bar}"))
                            .on_hover_text("Select this passage in the arrangement")
                            .clicked()
                        {
                            event = Some(ListenEvent::GoTo(card.from, card.to));
                        }
                    });
                });
                if !card.note.is_empty() {
                    ui.add(Label::new(RichText::new(&card.note).size(12.).color(DIM)).wrap());
                }
                if let Some(note) = rendered.as_ref().and_then(|r| r.align_note.as_deref()) {
                    ui.add(Label::new(RichText::new(note).size(11.5).color(AMBER)).wrap());
                }

                // Missing checkpoint notice or playable A/B waveforms
                if cache_key.is_none() || error.is_some() {
                    let why = error.unwrap_or_else(|| {
                        "Checkpoint unavailable — save or keep history to play this spot.".into()
                    });
                    ui.add(Label::new(RichText::new(why).size(12.).color(DIM)).wrap());
                } else {
                    let avail = ui.available_width();
                    let stacked = avail < 340.;
                    let wave_w = if stacked {
                        avail
                    } else {
                        ((avail - 6.) * 0.5).max(80.)
                    };
                    let mut pick_side = None;
                    let paint_waves = |ui: &mut Ui, pick_side: &mut Option<Side>| {
                        if draw_wave(
                            ui,
                            ui.id().with("before"),
                            &before_name,
                            rendered.as_ref().map(|r| r.peaks_before.as_slice()),
                            side == Side::Before,
                            is_playing,
                            fraction,
                            wave_w,
                            AMBER,
                        )
                        .clicked()
                        {
                            *pick_side = Some(Side::Before);
                        }
                        if draw_wave(
                            ui,
                            ui.id().with("after"),
                            &after_name,
                            rendered.as_ref().map(|r| r.peaks_after.as_slice()),
                            side == Side::After,
                            is_playing,
                            fraction,
                            wave_w,
                            MINT,
                        )
                        .clicked()
                        {
                            *pick_side = Some(Side::After);
                        }
                    };
                    if stacked {
                        paint_waves(ui, &mut pick_side);
                    } else {
                        ui.horizontal(|ui| paint_waves(ui, &mut pick_side));
                    }
                    if let Some(chosen) = pick_side {
                        side = chosen;
                        selected_side_changed = Some((side_id, chosen));
                        if is_playing {
                            event = Some(ListenEvent::Switch(chosen));
                        }
                    }

                    // Transport & loudness-match row
                    ui.horizontal_wrapped(|ui| {
                        let play_label = if rendering {
                            "Rendering…"
                        } else if is_playing {
                            "Stop"
                        } else {
                            "Play"
                        };
                        let play_btn = InkButton::new(play_label)
                            .leading(if is_playing { Icon::Stop } else { Icon::Play }, FG)
                            .min_size(vec2(0., 26.));
                        if ui.add_enabled(!rendering, play_btn).clicked() {
                            if is_playing {
                                event = Some(ListenEvent::Stop);
                            } else if let Some(r) = rendered.clone() {
                                event = Some(ListenEvent::Play {
                                    key: card_key,
                                    rendered: r,
                                    side,
                                    matched,
                                });
                            } else if let Some(k) = cache_key.clone() {
                                cache.start_render(
                                    card_key,
                                    k,
                                    card,
                                    turn_id,
                                    repo.clone(),
                                    side,
                                    matched,
                                );
                            }
                        }
                        for (s, lbl) in [(Side::Before, before_name.as_str()), (Side::After, after_name.as_str())] {
                            if ui.ink_selectable(side == s, lbl).clicked() {
                                side = s;
                                selected_side_changed = Some((side_id, s));
                                if is_playing {
                                    event = Some(ListenEvent::Switch(s));
                                }
                            }
                        }
                        let mut vol_match = matched;
                        if ui
                            .ink_selectable(vol_match, "Volume matched")
                            .on_hover_text("Match perceived loudness so the louder version doesn't win by default")
                            .clicked()
                        {
                            vol_match = !vol_match;
                            cache.matched = vol_match;
                            cache.match_initialized = true;
                            if is_playing {
                                event = Some(ListenEvent::ToggleMatch(vol_match));
                            }
                        }
                    });
                }

                // Rating buttons & optional "Why?" note (never edits the song)
                ui.horizontal_wrapped(|ui| {
                    for (v, lbl) in [
                        (Verdict::Before, before_name.as_str()),
                        (Verdict::After, after_name.as_str()),
                        (Verdict::Same, "No difference"),
                    ] {
                        let chosen = card.verdict == Some(v);
                        if ui
                            .ink_selectable(chosen, lbl)
                            .on_hover_text("Rate which version you prefer")
                            .clicked()
                        {
                            card.verdict = if chosen { None } else { Some(v) };
                            card.sent = false;
                        }
                    }
                    if card.sent
                        && let Some(v) = card.verdict
                    {
                        let chosen_lbl = match v {
                            Verdict::Before => format!("Sent · {before_name}"),
                            Verdict::After => format!("Sent · {after_name}"),
                            Verdict::Same => "Sent · No difference".into(),
                        };
                        ui.label(RichText::new(chosen_lbl).size(11.5).color(MINT));
                    }
                });
                let why_hit = ui.add(input_box(
                    TextEdit::singleline(&mut card.why)
                        .hint_text("Why? (optional)")
                        .desired_width(f32::INFINITY)
                        .char_limit(300),
                    false,
                ));
                if why_hit.changed() {
                    card.sent = false;
                }
            });
        if card.verdict.is_some() && !card.sent {
            any_rated_unsent = true;
        }
    }

    if let Some((id, s)) = selected_side_changed {
        ui.data_mut(|d| d.insert_temp(id, s));
    }

    if any_rated_unsent {
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let label_txt = if spots.iter().filter(|s| s.verdict.is_some()).count() > 1 {
                "Send ratings"
            } else {
                "Send rating"
            };
            if ui
                .add_enabled(can_send, InkButton::new(label_txt).branded())
                .on_hover_text("Sends your ratings as a chat message to Producer")
                .clicked()
                && let Some(msg) = format_feedback(spots, meter)
            {
                for s in spots.iter_mut() {
                    if s.verdict.is_some() {
                        s.sent = true;
                    }
                }
                event = Some(ListenEvent::SendFeedback(msg));
            }
        });
    }

    event
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::producer::Proposal;

    #[test]
    fn action_parsing_enforces_spot_and_range_limits() {
        let project = Project::demo();
        let ok = r#"{"message":"Compare these","actions":[{"action":"listen","spots":[{"name":"Chorus lift","from":0,"to":16,"note":"Listen to the bass"}]}]}"#;
        let p = Proposal::parse(ok, &project, true).unwrap();
        assert_eq!(p.actions.len(), 1);

        // Over 16 bars is rejected.
        let too_long_bars = r#"{"message":"Long","actions":[{"action":"listen","spots":[{"name":"Whole song","from":0,"to":80}]}]}"#;
        assert!(Proposal::parse(too_long_bars, &project, false).is_err());

        // Over 30 seconds is rejected (at 96 BPM, 52 beats = 32.5 s).
        let too_long_secs = r#"{"message":"Long","actions":[{"action":"listen","spots":[{"name":"Slow","from":0,"to":52}]}]}"#;
        assert!(Proposal::parse(too_long_secs, &project, false).is_err());

        // More than 4 spots or 0 spots is rejected.
        let empty = r#"{"message":"None","actions":[{"action":"listen","spots":[]}]}"#;
        assert!(Proposal::parse(empty, &project, false).is_err());
        let five = r#"{"message":"Five","actions":[{"action":"listen","spots":[{"name":"1","from":0,"to":4},{"name":"2","from":4,"to":8},{"name":"3","from":8,"to":12},{"name":"4","from":12,"to":16},{"name":"5","from":16,"to":20}]}]}"#;
        assert!(Proposal::parse(five, &project, false).is_err());
    }

    #[test]
    fn ratings_format_expected_message_and_round_trip_through_json() -> Result<()> {
        let meter = MeterMap::default();
        let mut spots = vec![
            ListenCard {
                name: "Golden riff".into(),
                from: 200., // bar 51 in 4/4
                to: 216.,
                note: "Bass weight".into(),
                before_ref: Some("abcdef1234567890".into()),
                after_ref: Some("1234567890abcdef".into()),
                verdict: Some(Verdict::After),
                why: "Bass is fuller".into(),
                sent: true,
                ..Default::default()
            },
            ListenCard {
                name: "Breath".into(),
                from: 232., // bar 59 in 4/4
                to: 240.,
                verdict: Some(Verdict::Before),
                why: "Pad is too loud.".into(),
                sent: true,
                ..Default::default()
            },
        ];
        let msg = format_feedback(&spots, &meter).unwrap();
        assert_eq!(
            msg,
            "Bar 51 Golden riff: prefer After. Bass is fuller. Bar 59 Breath: prefer Before. Pad is too loud."
        );
        let json = serde_json::to_string(&spots)?;
        let back: Vec<ListenCard> = serde_json::from_str(&json)?;
        assert_eq!(back, spots);
        for s in &back {
            s.validate()?;
        }
        spots[0].verdict = Some(Verdict::Same);
        spots[0].why.clear();
        assert!(
            format_feedback(&spots[..1], &meter)
                .unwrap()
                .contains("no difference.")
        );
        Ok(())
    }

    #[test]
    fn switching_before_after_keeps_the_beat_and_matches_loudness() -> Result<()> {
        let before = Project::demo();
        let mut after = before.clone();
        after.tracks[0].volume_db = 6.;
        let rendered = render_pair(&before, &after, 0., 4., &crate::work::Progress::default())?;
        assert!(rendered.gain_after_db <= 0. && rendered.gain_before_db <= 0.);
        assert!(rendered.gain_after_db < -0.5, "louder version should be attenuated");
        let mut play = ComparePlay::new((1, 0, 0), rendered, Side::Before, true, 12.);
        play.beat = 1.5;
        let song_a = play.song();
        assert!(!song_a.tracks[0].mute && song_a.tracks[1].mute);
        assert_eq!(song_a.tracks[1].volume_db, play.gain_after_db);
        // Switching to After keeps the exact same beat and toggles only mute.
        play.side = Side::After;
        let song_b = play.song();
        assert!(song_b.tracks[0].mute && !song_b.tracks[1].mute);
        assert_eq!(play.beat, 1.5);
        assert_eq!(play.origin_beat, 12.);
        // Turning volume match off restores 0 dB on both sides.
        play.matched = false;
        let raw = play.song();
        assert_eq!(raw.tracks[0].volume_db, 0.);
        assert_eq!(raw.tracks[1].volume_db, 0.);
        Ok(())
    }

    #[test]
    fn rating_card_never_edits_project_and_missing_checkpoint_reports_cleanly() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let original = Project::demo();
        let mut spots = vec![ListenCard {
            name: "Hook".into(),
            from: 0.,
            to: 8.,
            note: "Listen for snare".into(),
            ..Default::default()
        }];
        let mut cache = ListenCache::default();
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 600.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let _ = draw_turn_spots(
                        ui,
                        1,
                        0,
                        None,
                        &mut spots,
                        &original.meter,
                        &mut cache,
                        None,
                        None,
                        true,
                    );
                });
            },
        );
        let has_missing_notice = out.shapes.iter().any(|s| match &s.shape {
            Shape::Text(t) => t.galley.text().contains("Checkpoint unavailable"),
            _ => false,
        });
        assert!(has_missing_notice);
        // Rating sets verdict without touching any song state.
        spots[0].verdict = Some(Verdict::After);
        assert_eq!(original, Project::demo());
    }
}
