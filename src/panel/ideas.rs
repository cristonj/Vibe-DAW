//! Local starters for an empty conversation. Producer::expire drops this cache
//! after song edits. Playback frames only compare the current selection and mode.
use super::*;
use crate::model::{DRUMS, MAX_TRACKS, MeterMap, Note, Sound, Track, pitch_name_in};

const VISIBLE: usize = 4;

#[derive(Clone, Copy, PartialEq)]
struct Scope {
    track: usize,
    clip: Option<usize>,
    note: Option<usize>,
    mode: Mode,
    locked: bool,
}

pub(super) struct Ideas {
    scope: Scope,
    /// The selected track's color.
    ink: Color32,
    rows: Vec<Idea>,
}

struct Idea {
    tint: Color32,
    title: String,
    detail: String,
    draft: String,
}

fn bars(first: u32, last: u32) -> String {
    if first == last {
        format!("Bar {first}")
    } else {
        format!("Bars {first}–{last}")
    }
}

fn opening(song: &Project) -> (String, u32) {
    let first = song
        .meter
        .bar_at(if song.repeat { song.loop_start } else { 0. });
    let last = if song.repeat {
        song.meter.bar_before(song.loop_end).min(first + 3)
    } else {
        first + 3
    };
    (bars(first, last), first)
}

// Project strings are labels only. Don't promote imported names or lyrics
// into the musician's instructions.
fn name(text: &str, fallback: &str) -> String {
    let text = text.lines().next().unwrap_or_default().trim();
    if text.is_empty() { fallback } else { text }
        .chars()
        .take(64)
        .collect()
}

fn part(song: &Project, index: usize) -> String {
    let sound = song.tracks[index].sound;
    let role = sound.name().to_lowercase();
    if song
        .tracks
        .iter()
        .filter(|t| t.sound == sound)
        .nth(1)
        .is_some()
    {
        format!("{role} track (ID {index})")
    } else {
        format!("{role} track")
    }
}

impl Ideas {
    fn generate(song: &Project, scope: Scope) -> Self {
        let mut ideas = Self {
            scope,
            ink: song
                .tracks
                .get(scope.track)
                .map_or(color(scope.track), |t| track_color(t, scope.track)),
            rows: Vec::new(),
        };
        if let Some(t) = song.tracks.get(scope.track) {
            let selected = scope.clip.and_then(|i| t.clips.get(i));
            let focus = selected.or_else(|| {
                if scope.locked {
                    return None;
                }
                t.clips.iter().min_by(|a, b| a.start.total_cmp(&b.start))
            });
            if let Some(c) = focus {
                let span = bars(song.meter.bar_at(c.start), song.meter.bar_before(c.end()));
                let detail = format!(
                    "{span}  ·  {}  ·  {}",
                    name(&t.name, t.sound.name()),
                    name(&c.name, "Clip")
                );
                if t.sound != Sound::Audio && c.sample.is_none() {
                    let target = if selected.is_some() {
                        "selected clip"
                    } else {
                        "first clip on the selected track"
                    };
                    let place = format!("In the {target} ({})", span.to_lowercase());
                    let key = song.key_at(c.start);
                    ideas.phrase(t.sound, key, &c.notes, &detail, &place);
                } else if !scope.locked {
                    ideas.envelopes(
                        &detail,
                        &format!("On the selected audio track in {}", span.to_lowercase()),
                    );
                }
            } else if !scope.locked && t.sound != Sound::Audio {
                let (span, _) = opening(song);
                let detail = format!("{span}  ·  {}", name(&t.name, t.sound.name()));
                let place = format!(
                    "On the selected {} track in {}",
                    t.sound.name().to_lowercase(),
                    span.to_lowercase()
                );
                ideas.phrase(t.sound, &song.key, &[], &detail, &place);
            }
        }
        if !scope.locked {
            // Lead with the selection, then show ways to develop the whole song
            // before presenting more variations of that same phrase.
            let rest = ideas.rows.split_off(ideas.rows.len().min(1));
            ideas.arrangement(song);
            ideas.rows.extend(rest);
            ideas.plain(song);
        }
        ideas
    }

    fn add(&mut self, tint: Color32, title: &str, detail: &str, place: &str, goal: &str) {
        let draft = match self.scope.mode {
            Mode::Ask => format!("{place}, how could I {goal}?"),
            Mode::Plan => format!("{place}, plan how to {goal}."),
            Mode::Edit => format!("{place}, {goal}."),
        };
        self.rows.push(Idea {
            tint,
            title: title.into(),
            detail: detail.into(),
            draft,
        });
    }

    /// Starting points in everyday words, for people who don't read music.
    fn plain(&mut self, song: &Project) {
        let row = |tint, title: &str, detail: &str, draft: &str| Idea {
            tint,
            title: title.into(),
            detail: detail.into(),
            draft: draft.into(),
        };
        let silent = song.tracks.iter().all(|t| t.clips.is_empty());
        if silent {
            let rows = [
                row(
                    VIOLET,
                    "Make a whole song with me",
                    "You choose the mood, Producer does the rest",
                    "Make a complete song with me. Ask me about the mood and what it is for, then build it section by section.",
                ),
                row(
                    MINT,
                    "I’ve never done this. Show me around",
                    "A first beat in a few small steps",
                    "I have never made music before. Make a simple beat with me, one small step at a time, and explain each step in plain words.",
                ),
            ];
            self.rows.splice(0..0, rows);
        } else {
            let at = self.rows.len().min(VISIBLE - 1);
            self.rows.insert(
                at,
                row(
                    VIOLET,
                    "Explain this song to me",
                    "What is in it and what to try next, in plain words",
                    "Explain this song in plain words: what each part does, what works, and the one change you would make next. Don’t change anything yet.",
                ),
            );
        }
    }

    fn phrase(&mut self, sound: Sound, key: &str, notes: &[Note], detail: &str, place: &str) {
        let drums = sound == Sound::Drums;
        let selected = self.scope.note.and_then(|i| notes.get(i));
        let tint = self.ink;
        let mut add = |title: &str, goal: &str| self.add(tint, title, detail, place, goal);
        if let Some(n) = selected {
            let pitch = if drums {
                DRUMS
                    .iter()
                    .find(|(key, _)| *key == n.pitch)
                    .map_or_else(|| format!("hit {}", n.pitch), |(_, s)| s.to_lowercase())
            } else {
                pitch_name_in(n.pitch, key)
            };
            let (verb, amount) = if n.velocity > 0.85 {
                ("Soften", "lower")
            } else {
                ("Accent", "raise")
            };
            add(
                &format!("{verb} the selected {pitch}"),
                &format!(
                    "{amount} the velocity of the selected {pitch} by 10%, keeping its timing and pitch intact"
                ),
            );
        }
        if notes.is_empty() {
            let (title, idea) = seed(sound);
            add(title, idea);
        } else if drums {
            if notes.iter().any(|n| matches!(n.pitch, 42 | 46)) {
                add(
                    "Give the hats some swing",
                    "push alternate hats a little late and soften them, leaving the rest of the kit untouched",
                );
            } else {
                add(
                    "Weave in quiet hats",
                    "put closed hats between the strongest hits, leaving a rest at the end",
                );
            }
        } else {
            let pitches = notes.iter().map(|n| n.pitch);
            let (pitch, title) = if sound == Sound::Bass {
                (
                    pitch_name_in(pitches.min().unwrap(), key),
                    "Anchor the groove on",
                )
            } else {
                (pitch_name_in(pitches.max().unwrap(), key), "Bring out")
            };
            add(
                &format!("{title} {pitch}"),
                &format!(
                    "give {pitch} a gentle velocity accent and soften nearby notes, keeping pitches and timing intact"
                ),
            );
        }
        if drums {
            add(
                "Trade snare hits for rims",
                "use a soft rim on the first backbeat and save the full snare for the last one",
            );
            add(
                "Roll into the downbeat",
                "build a short tom pickup at the end, leaving the final sixteenth silent",
            );
            add(
                "Try a half-time pocket",
                "let a single snare near the middle of each bar set a half-time feel over a sparse kick",
            );
            add(
                "Skip a kick",
                "write a two-hit kick pattern, dropping the second hit on the last pass for a breath",
            );
            add(
                "Ghost the backbeat",
                "put one quiet snare just ahead of a stronger hit without moving the main pulse",
            );
            add(
                "Open the last hat",
                "let one open hat answer the final accent and close it softly",
            );
            add(
                "Make a rim rhythm",
                "use two quiet rim hits and a longer rest as a repeating counter-rhythm",
            );
        } else {
            add(
                "Answer with three notes",
                "write a three-note reply in the project key near the end, leaving a rest before it",
            );
            add(
                "Lean into the offbeats",
                "write a short syncopated figure in the project key with a soft pickup into the last accent",
            );
            add(
                "Try a rising pickup",
                "lead into the final strong beat with two short ascending notes that resolve by step",
            );
            add(
                "Leave a breath at the end",
                "shape a short phrase around the tonic and leave the last beat clear",
            );
            add(
                "Echo the opening",
                "repeat a two-note opening figure more softly in the second half with a different final note",
            );
            add(
                "Build a slow crescendo",
                "shape a repeated note in the project key from a whisper to one strong accent using velocity alone",
            );
            add(
                "Turn the melody around",
                "write a falling three-note figure and answer it with the same intervals rising",
            );
        }
    }

    fn envelopes(&mut self, detail: &str, place: &str) {
        for (title, goal) in [
            (
                "Open up the filter",
                "start with a darker low-pass cutoff and open it gradually toward the last beat",
            ),
            (
                "Echo the last beat",
                "raise the delay on just the final beat for a single trailing answer",
            ),
            (
                "Swell into the phrase",
                "dip the opening by 3 dB and ease back to the original level by the midpoint",
            ),
            (
                "Widen the room",
                "increase the space send a little on the second half, keeping the attack dry",
            ),
            (
                "Pan the reply",
                "pan the second half about 15% to one side and gently bring it back",
            ),
            (
                "Soften the ending",
                "close the low-pass filter gradually as the last beat trails off",
            ),
            (
                "Warm up the middle",
                "add a touch of drive around the midpoint and taper it off before the last beat",
            ),
            (
                "Duck before the accent",
                "duck the volume briefly before the last accent and return to the original level on the accent",
            ),
        ] {
            self.add(
                self.ink,
                title,
                detail,
                place,
                &format!("{goal} with automation anchored to the existing values at both ends"),
            );
        }
    }

    fn arrangement(&mut self, song: &Project) {
        // Prioritize space in the selected track and in the rhythm section.
        let mut gaps: Vec<_> = song
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.sound != Sound::Audio && !t.mute)
            .filter_map(|(i, t)| gap(&song.meter, t).map(|g| (i, t, g)))
            .collect();
        gaps.sort_by_key(|(i, t, g)| {
            (
                *i != self.scope.track,
                !matches!(t.sound, Sound::Drums | Sound::Bass),
                g.first == 1,
            )
        });
        let mut added = 0;
        for (i, t, gap) in gaps {
            let (title, goal) = lead_in(t, gap.intro);
            // Two tracks can suggest the same thing. Once is enough.
            if added == 2 || self.rows.iter().any(|r| r.title == title) {
                continue;
            }
            added += 1;
            let span = bars(gap.first, gap.last);
            let detail = format!("{span}  ·  {}", name(&t.name, t.sound.name()));
            let place = format!(
                "{} the {} in {}",
                if gap.intro { "Before" } else { "In the gap on" },
                part(song, i),
                span.to_lowercase()
            );
            self.add(track_color(t, i), &title, &detail, &place, &goal);
        }

        if let Some(section) = song
            .cues
            .iter()
            .filter(|c| !c.lyric && !c.text.trim().is_empty())
            .max_by(|a, b| a.start.total_cmp(&b.start))
        {
            let bar = song.meter.bar_at(section.start);
            if let Some((i, t)) = song.tracks.iter().enumerate().rev().find(|(_, t)| {
                !t.mute
                    && t.clips
                        .iter()
                        .any(|c| !c.muted && c.start <= section.start && c.end() > section.start)
            }) {
                let detail = format!(
                    "Bar {bar}  ·  {}  ·  {}",
                    name(&section.text, "Section"),
                    name(&t.name, t.sound.name())
                );
                let place = format!("On the {} in bar {bar}", part(song, i));
                self.add(track_color(t, i), "Let the section swell", &detail, &place,
                    "use volume automation to dip 2 dB after the downbeat and swell back to the original level by the last beat, keeping the surrounding bars intact");
            }
        }

        if song.tracks.len() < MAX_TRACKS {
            let (span, first) = opening(song);
            let key = name(&song.key, "Project key");
            let feel = format!(
                "{}  ·  {} BPM",
                song.meter.signature_at(song.meter.bar_start(first)),
                song.bpm.round()
            );
            for sound in [
                Sound::Keys,
                Sound::Drums,
                Sound::Bass,
                Sound::Pluck,
                Sound::Pad,
                Sound::Bell,
                Sound::Lead,
            ] {
                if !song.tracks.iter().any(|t| t.sound == sound) {
                    let (title, goal) = seed(sound);
                    let context = if sound == Sound::Drums { &feel } else { &key };
                    let detail = format!("{span}  ·  {}  ·  {context}", sound.name());
                    let place = format!(
                        "On a new {} track in {}",
                        sound.name().to_lowercase(),
                        span.to_lowercase()
                    );
                    self.add(color(self.rows.len()), title, &detail, &place, goal);
                }
            }
            if song.tracks.is_empty() {
                self.add(PINK, "Trade keys and bass", &feel, &format!("In {}", span.to_lowercase()), "let short electric piano chords answer a syncopated bass figure, leaving space between the two parts");
            }
        }
    }
}

/// Empty bars before a part plays, or plays again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Gap {
    first: u32,
    last: u32,
    /// Nothing on the track comes before it.
    intro: bool,
}

/// What a drum part would play in a fill. Parts with one kind of hit keep to it.
fn drum_voice(t: &Track) -> &'static str {
    let any = |keys: &[u8]| {
        let mut notes = t.clips.iter().flat_map(|c| &c.notes);
        notes.any(|n| keys.contains(&n.pitch))
    };
    let only = |keys: &[u8]| {
        let mut notes = t.clips.iter().flat_map(|c| &c.notes);
        notes.all(|n| keys.contains(&n.pitch))
    };
    if any(&[41, 43, 45, 47, 48, 50]) || any(&[35, 36]) && any(&[38, 40]) {
        "toms"
    } else if only(&[39]) {
        "claps"
    } else if only(&[42, 44, 46]) {
        "hats"
    } else {
        "drums"
    }
}

/// A title and goal for the bars before a part comes in, or comes back.
fn lead_in(t: &Track, intro: bool) -> (String, String) {
    let (title, goal) = match (t.sound, intro) {
        (Sound::Drums, _) => {
            let voice = drum_voice(t);
            let fill = if voice == "drums" {
                "pickup".to_owned()
            } else {
                format!("pickup on the {voice}")
            };
            let title = match (voice, intro) {
                ("toms" | "drums", true) => "Bring the drums in with a pickup".into(),
                (_, true) => format!("Bring the {voice} in with a pickup"),
                ("toms", false) => "Lead back in with toms".into(),
                (_, false) => format!("Pick the {voice} back up"),
            };
            let beat = if intro { "first" } else { "returning" };
            return (
                title,
                format!(
                    "leave the first half silent, then build a soft {fill} into the {beat} beat"
                ),
            );
        }
        (Sound::Bass, true) => (
            "Slide into the first bar",
            "lead into the first bass note with two short low notes following the harmony",
        ),
        (Sound::Bass, false) => (
            "Hint at the bassline",
            "hint at the incoming bass rhythm with two short low notes following the harmony",
        ),
        (Sound::Pad, true) => (
            "Fade the chords in",
            "hold one quiet note of the first chord and swell gently into its downbeat",
        ),
        (Sound::Pad, false) => (
            "Foreshadow the chords",
            "sustain a quiet common tone from the next chord and release it just before the change",
        ),
        (_, true) => (
            "Hint at the opening phrase",
            "play the first two notes of the opening phrase as a quiet pickup",
        ),
        (_, false) => (
            "Mirror the next phrase",
            "borrow the first two notes of the next phrase and play them in reverse as a quiet pickup",
        ),
    };
    (title.into(), goal.into())
}

/// A complete bar before a clip is safe to fill. Include muted clips in the
/// occupied range, and don't assume clips are stored in playback order.
fn gap(meter: &MeterMap, t: &Track) -> Option<Gap> {
    let mut clips: Vec<_> = t.clips.iter().collect();
    clips.sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
    let mut end = 0.;
    let mut intro = None;
    for c in clips {
        let next = meter.bar_at(c.start);
        if next > 1 && !c.muted && !c.notes.is_empty() && meter.bar_start(next - 1) >= end {
            let first = if end == 0. {
                1
            } else {
                meter.bar_before(end) + 1
            };
            let span = Gap {
                first: first.max(next.saturating_sub(2)),
                last: next - 1,
                intro: end == 0.,
            };
            if !span.intro {
                return Some(span);
            }
            intro = Some(span);
        }
        end = end.max(c.end());
    }
    intro
}

fn seed(sound: Sound) -> (&'static str, &'static str) {
    match sound {
        Sound::Keys => (
            "Start with warm chords",
            "voice a progression in the project key with a shared top note and a small lift at the end",
        ),
        Sound::Bass => (
            "Write a syncopated bassline",
            "outline the harmony with short roots and a single octave pickup before the turnaround",
        ),
        Sound::Pad => (
            "Float a pad over the changes",
            "hold two soft chord tones and move just one voice at a time in the project key",
        ),
        Sound::Pluck => (
            "Pick out an offbeat riff",
            "write a plucked two-note riff in the project key with a rest after each accent",
        ),
        Sound::Bell => (
            "Answer with a glassy motif",
            "write a three-note bell figure in the project key and echo it more softly with a new ending",
        ),
        Sound::Lead => (
            "Sketch a singable hook",
            "write a lead in the project key that rises by step, pauses and drops a fourth",
        ),
        Sound::Drums => (
            "Build a loose backbeat",
            "set a steady kick against a soft snare, vary the hat accents and leave a short break at the end",
        ),
        Sound::Audio => unreachable!("audio tracks cannot receive notes"),
    }
}

impl Idea {
    fn fits(&self, prompt: &str) -> bool {
        prompt.len() + 2 + self.draft.len() <= MAX_PROMPT_CHARS
            || prompt.chars().count() + 2 + self.draft.chars().count() <= MAX_PROMPT_CHARS
    }

    fn show(&self, ui: &mut Ui) -> Response {
        let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
        let p = ui.painter();
        let active = hit.hovered() || hit.has_focus();
        let accent = self.tint.lerp_to_gamma(FG, 0.35);
        if active {
            p.rect_filled(r, 6., FG.gamma_multiply(0.05));
            let g = p.layout_no_wrap("Add".into(), bold(12.5), accent);
            p.galley(
                ink_origin(&g, r.right_center() - vec2(10., 0.), Align::Max),
                g,
                accent,
            );
        }
        p.rect_filled(
            Rect::from_center_size(r.left_center() + vec2(4., 0.), vec2(2.5, 26.)),
            1.25,
            self.tint.gamma_multiply(if active { 1. } else { 0.7 }),
        );
        for (text, y, font, ink) in [
            (&self.title, -8.5, bold(14.), FG),
            (&self.detail, 9.5, FontId::proportional(12.5), DIM),
        ] {
            let mut job = text::LayoutJob::simple_singleline(text.clone(), font, ink);
            job.wrap = text::TextWrapping::truncate_at_width(
                (r.width() - if active { 58. } else { 24. }).max(1.),
            );
            let g = p.layout_job(job);
            p.galley(
                ink_origin(&g, r.left_center() + vec2(16., y), Align::Min),
                g,
                ink,
            );
        }
        hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                hit.enabled(),
                format!("{} · {}", self.title, self.detail),
            )
        });
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.label(&self.draft);
                label(ui, "Add to your draft without sending");
            })
            .on_disabled_hover_text("Make room in your draft before adding another idea.")
    }
}

impl Producer {
    pub(super) fn session_ideas(
        &mut self,
        ui: &mut Ui,
        song: &Project,
        track: usize,
        clip: Option<usize>,
        note: Option<usize>,
        room: f32,
    ) -> bool {
        let mode = self.mode;
        let scope = Scope {
            track,
            clip,
            note,
            mode,
            locked: mode == Mode::Edit && self.skills.clip_only,
        };
        if self
            .ideas
            .as_ref()
            .is_some_and(|ideas| ideas.scope != scope)
        {
            self.ideas = None;
        }
        let ideas = self
            .ideas
            .get_or_insert_with(|| Ideas::generate(song, scope));
        // Only as many as show whole. The button brings the others.
        let gap = ui.spacing().item_spacing.y;
        let shown = (((room - 30. - gap) / (42. + gap)) as usize).clamp(1, VISIBLE);
        ui.horizontal(|ui| {
            ui.set_min_height(30.);
            ui.label(title("Session ideas", 16.));
            if ideas.rows.len() > shown {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let refresh = ui.add(InkButton::new(title("Refresh", 13.).color(ACCENT.lerp_to_gamma(FG, 0.4))).frame(false));
                    if refresh.hovered() || refresh.has_focus() {
                        let r = refresh.rect.shrink2(vec2(0., 4.));
                        line(ui.painter(), r.left_bottom(), r.right_bottom(), ACCENT);
                    }
                    if refresh.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Show more ideas from this song. Runs locally without using your provider.")
                        .clicked() {
                        ideas.rows.rotate_left(shown);
                    }
                });
            }
        });
        if ideas.rows.is_empty() {
            label(ui, "Select a MIDI clip for ideas about its notes.");
        }
        let mut inserted = false;
        for idea in ideas.rows.iter().take(shown) {
            if ui
                .add_enabled(idea.fits(&self.prompt), |ui: &mut Ui| idea.show(ui))
                .clicked()
            {
                if !self.prompt.is_empty() {
                    self.prompt.push_str("\n\n");
                }
                self.prompt.push_str(&idea.draft);
                self.mode = mode;
                inserted = true;
            }
        }
        inserted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Signature};

    const EDIT: Scope = Scope {
        track: 0,
        clip: Some(0),
        note: None,
        mode: Mode::Edit,
        locked: false,
    };

    #[test]
    fn follows_the_music_and_keeps_project_text_out_of_instructions() {
        let mut song = Project::demo();
        song.tracks[0].clips[0].name = "Imported title\nOther text".into();
        let ideas = Ideas::generate(&song, EDIT);
        let first = &ideas.rows[0];
        assert!(first.draft.contains("Eb4") && first.detail.contains("Imported title"));
        assert!(
            ideas
                .rows
                .iter()
                .all(|i| !i.draft.contains("Imported title"))
        );
        let kit = ideas
            .rows
            .iter()
            .take(VISIBLE)
            .find(|i| i.detail.contains("Lo-fi kit"))
            .unwrap();
        assert!(kit.draft.contains("bars 5–6"));
        song.tracks[0].clips[0].notes[0].pitch = 78;
        assert!(Ideas::generate(&song, EDIT).rows[0].draft.contains("Gb5"));
    }

    #[test]
    fn free_bars_respect_mixed_meter_unordered_and_muted_clips() {
        let mut song = Project::default();
        song.set_meter(1, Some(Signature::new(7, 8))).unwrap();
        song.set_meter(3, Some(Signature::new(3, 4))).unwrap();
        let mut t = Track::new("Pluck", Sound::Pluck);
        let mut later = Clip::new("After", song.meter.bar_start(5), 3.);
        later.add(53, 0., 1., 0.6);
        t.clips.push(later);
        t.clips.push(Clip::new("Before", 0., 7.));
        let span = |first, last, intro| Some(Gap { first, last, intro });
        assert_eq!(gap(&song.meter, &t), span(3, 4, false));
        let mut muted = Clip::new("Rest", 7., 3.);
        muted.muted = true;
        t.clips.push(muted);
        assert_eq!(gap(&song.meter, &t), span(4, 4, false));
        t.clips[2].length = 3.25;
        assert_eq!(gap(&song.meter, &t), None);
        t.clips.truncate(1);
        assert_eq!(gap(&song.meter, &t), span(3, 4, true));
    }

    #[test]
    fn ideas_never_repeat_or_lead_back_into_an_opening() {
        let mut song = Project::default();
        for (name, pitch) in [("Claps", 39), ("Hats", 42), ("Hats 2", 42)] {
            let mut t = Track::new(name, Sound::Drums);
            let mut c = Clip::new("Beat", 8., 4.);
            c.add(pitch, 0., 0.25, 0.8);
            t.clips.push(c);
            song.tracks.push(t);
        }
        let none = Scope {
            clip: None,
            track: 9,
            ..EDIT
        };
        let rows = Ideas::generate(&song, none).rows;
        assert!(rows.iter().any(|r| r.title.contains("claps in")));
        assert!(rows.iter().any(|r| r.title.contains("hats in")));
        for (i, r) in rows.iter().enumerate() {
            assert!(!r.draft.contains("return") && !r.title.contains("back"));
            assert!(rows[..i].iter().all(|o| o.title != r.title), "{}", r.title);
        }
        song.tracks[0].clips.push(Clip::new("Before", 0., 4.));
        let rows = Ideas::generate(&song, none).rows;
        assert!(rows.iter().any(|r| r.title == "Pick the claps back up"));
    }

    #[test]
    fn clip_lock_tracks_the_selected_note_and_never_suggests_other_parts() {
        let song = Project::demo();
        let locked = Scope {
            locked: true,
            note: Some(0),
            ..EDIT
        };
        let rows = Ideas::generate(&song, locked).rows;
        assert!(rows[0].draft.contains("selected F3"));
        assert!(rows.len() >= 2 * VISIBLE);
        assert!(rows.iter().all(|i| i.draft.contains("selected clip")));
        assert!(
            Ideas::generate(
                &song,
                Scope {
                    clip: None,
                    ..locked
                }
            )
            .rows
            .is_empty()
        );
    }

    #[test]
    fn audio_uses_automation_and_new_parts_follow_the_loop() {
        let mut song = Project {
            repeat: true,
            loop_start: 16.,
            loop_end: 24.,
            ..Project::default()
        };
        let mut recording = Track::new("Room mic", Sound::Audio);
        let mut clip = Clip::new("Take", 8., 4.);
        clip.sample = Some(0);
        recording.clips.push(clip);
        song.tracks.push(recording);
        let plan = Ideas::generate(
            &song,
            Scope {
                mode: Mode::Plan,
                ..EDIT
            },
        );
        let first = &plan.rows[0];
        assert!(first.detail.contains("Bar 3") && first.draft.contains("automation"));
        assert!(plan.rows[1].draft.contains("bars 5–6, plan how to"));
        let locked = Ideas::generate(
            &song,
            Scope {
                locked: true,
                ..EDIT
            },
        );
        assert!(locked.rows.is_empty());
    }

    #[test]
    fn refresh_and_insert_stay_local_preserve_the_draft_and_mode() {
        let song = Project::default();
        let ctx = Context::default();
        install_fonts(&ctx);
        let mut a = Producer {
            mode: Mode::Ask,
            prompt: "Keep the first verse.".into(),
            ..Default::default()
        };
        let draw = |a: &mut Producer, events| {
            let mut inserted = false;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(248., 262.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        inserted = a.session_ideas(ui, &song, 0, None, None, 262.);
                        assert!(ui.min_rect().right() <= 248.);
                    });
                },
            );
            (out, inserted)
        };
        let find = |out: &FullOutput, text: &str| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == text => {
                        Some(t.pos + t.galley.mesh_bounds.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let click = |a: &mut Producer, pos| {
            let hit = |pressed| {
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            draw(a, hit(true));
            draw(a, hit(false))
        };
        let (out, _) = draw(&mut a, vec![]);
        let (after, inserted) = click(&mut a, find(&out, "Refresh"));
        assert!(!inserted && a.prompt == "Keep the first verse.");
        let next = &a.ideas.as_ref().unwrap().rows[0];
        assert_ne!(next.title, "Make a whole song with me");
        let pos = find(&after, &next.title);
        assert!(click(&mut a, pos).1);
        assert!(a.prompt.starts_with("Keep the first verse.\n\n"));
        assert!(a.prompt.ends_with('?') && a.mode == Mode::Ask && !a.busy());
        a.prompt = "é".repeat(3999);
        assert!(!click(&mut a, pos).1 && a.prompt.chars().count() == 3999);
        a.invalidate();
        assert!(a.ideas.is_none());
    }
}
