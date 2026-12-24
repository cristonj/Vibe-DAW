//! Validates proposed music edits and applies them to a project snapshot.

use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
pub(crate) mod attachments;
mod context;
mod inspect;
mod measure;
mod online;
mod ops;
use ops::{Ids, separate};
mod script;
mod workspace;
pub(crate) use workspace::tools;
pub use workspace::{Answer, Options};
pub mod actions;
pub mod board;
pub mod places;
use actions::Action;
pub(crate) mod sample_catalog;
mod sample_render;
pub(crate) mod sample_sources;
mod sampling;
#[cfg(test)]
mod tests;
pub use context::{INSTRUCTIONS, Prompt};
mod learned;
pub mod skills;
pub use skills::Skills;

const AUTOMATION_BUDGET: usize = 4096;
const POINTS_PER_EDIT: usize = 1024;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Reply {
    message: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    edits: Vec<serde_json::Value>,
    #[serde(default)]
    actions: Vec<Action>,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
    Sample(sampling::Part),
    Track {
        name: String,
        sound: Sound,
        /// Lets a bus or a track to record on start without a clip.
        #[serde(default)]
        bus: bool,
        #[serde(default)]
        empty: bool,
    },
    Clip {
        track: usize,
        name: String,
        start: f32,
        length: f32,
        notes: Vec<Note>,
    },
    Patch {
        track: usize,
        clip: usize,
        remove: Vec<usize>,
        add: Vec<Note>,
    },
    Drums {
        track: usize,
        name: String,
        start: f32,
        lanes: BTreeMap<String, String>,
    },
    Repeat {
        track: usize,
        clip: usize,
        count: usize,
    },
    Notes {
        track: usize,
        clip: usize,
        notes: Vec<Note>,
    },
    /// Without a track it is the master's volume.
    Automation {
        #[serde(default)]
        track: Option<usize>,
        target: ops::Lane,
        points: Vec<ops::Knot>,
    },
    Mix {
        track: usize,
        volume_db: Option<f32>,
        pan: Option<f32>,
        cutoff: Option<f32>,
        drive: Option<f32>,
        delay: Option<f32>,
        space: Option<f32>,
    },
    Meter {
        bar: u32,
        numerator: u8,
        denominator: u8,
    },
    Tempo {
        bpm: f32,
    },
    Cue {
        start: f32,
        text: String,
        lyric: bool,
    },
}

enum Step {
    Basic(Edit),
    More(Box<ops::Op>),
}
impl Step {
    fn read(value: &serde_json::Value) -> Result<Self> {
        match ops::Op::deserialize(value) {
            Ok(op) => Ok(Self::More(Box::new(op))),
            Err(e) if e.to_string().starts_with("unknown variant") => {
                Ok(Self::Basic(Edit::deserialize(value)?))
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// A complete edit in a streaming reply can identify a draft, never authorize a change.
/// The whole proposal still has to pass all project and permission checks.
pub(crate) fn draft_stage(bytes: &[u8]) -> Option<&'static str> {
    let edit = match Step::read(&serde_json::from_slice(bytes).ok()?).ok()? {
        Step::Basic(edit) => edit,
        Step::More(op) => return Some(op.stage()),
    };
    Some(match edit {
        Edit::Sample(_) => "Drafting a sample arrangement",
        Edit::Track { .. } => "Drafting a track",
        Edit::Clip { .. } => "Drafting a MIDI clip",
        Edit::Patch { .. } | Edit::Notes { .. } => "Drafting MIDI notes",
        Edit::Drums { .. } => "Drafting a drum pattern",
        Edit::Repeat { .. } => "Drafting repeats",
        Edit::Automation { .. } => "Drafting automation",
        Edit::Mix { .. } => "Drafting mix settings",
        Edit::Meter { .. } => "Drafting a meter change",
        Edit::Tempo { .. } => "Drafting a tempo change",
        Edit::Cue { lyric: true, .. } => "Drafting lyrics",
        Edit::Cue { .. } => "Drafting a section cue",
    })
}

fn grid(name: &str, start: f32, lanes: BTreeMap<String, String>, meter: &MeterMap) -> Result<Clip> {
    let steps = lanes.values().next().context("Missing drum lanes")?.len();
    let mut c = Clip::new(name, start, steps as f32 * 0.25);
    let first = meter.bar_at(start);
    let last = meter.bar_before(c.end());
    ensure!(
        (1..=256).contains(&steps)
            && (first..first + 16).contains(&last)
            && meter.bar_start(first) == start
            && meter.bar_start(last + 1) == c.end(),
        "Use 1–16 complete bars on the project grid, up to 256 sixteenth steps"
    );
    for (key, lane) in lanes {
        let pitch = key
            .parse::<u8>()
            .context("Use MIDI pitch numbers for drum lanes")?;
        ensure!(key == pitch.to_string(), "Invalid drum lane number");
        ensure!(
            DRUMS.iter().any(|r| r.0 == pitch) && lane.len() == steps,
            "Invalid lane or mismatched drum grid length"
        );
        for (i, hit) in lane.bytes().enumerate() {
            let velocity = match hit {
                b'X' => 0.98,
                b'x' => 0.72,
                b'o' => 0.36,
                b'.' => continue,
                _ => bail!("Unsupported drum step"),
            };
            c.add(pitch, i as f32 * 0.25, 0.25, velocity);
        }
    }
    ensure!(!c.notes.is_empty(), "Empty drum pattern");
    Ok(c)
}

/// Limits on one request, by object identity so they survive reordering.
#[derive(Clone, Default)]
struct Scope {
    /// The only clip that may change.
    target: Option<u64>,
    /// Clips and lanes too dense to send whole. Reading one lifts its limit.
    omitted: HashSet<u64>,
    omitted_lanes: HashSet<(u64, AutomationTarget)>,
}

#[derive(Debug)]
pub struct Proposal {
    pub message: String,
    pub changes: Vec<String>,
    pub notes: Option<String>,
    pub checks: Vec<String>,
    pub actions: Vec<Action>,
    /// The song this started from, for combining it with later edits.
    pub base: Project,
    pub project: Project,
}
impl Proposal {
    #[cfg(test)]
    pub fn parse(raw: &str, source: &Project, ask: bool) -> Result<Self> {
        Self::parse_scoped(
            raw,
            source,
            ask,
            &Scope::default(),
            &mut sampling::Sampler::new(&|| false, &|_| {}),
        )
    }
    fn parse_scoped(
        raw: &str,
        source: &Project,
        ask: bool,
        scope: &Scope,
        sampler: &mut sampling::Sampler<'_>,
    ) -> Result<Self> {
        let raw = raw.trim().trim_start_matches("\u{feff}");
        let raw = raw
            .strip_prefix("\x60\x60\x60json")
            .or_else(|| raw.strip_prefix("\x60\x60\x60"))
            .unwrap_or(raw)
            .trim_end_matches("\x60\x60\x60")
            .trim();
        let reply: Reply = match serde_json::from_str(raw) {
            Ok(r) => r,
            Err(_) if !raw.starts_with('{') && !raw.is_empty() => Reply {
                message: raw.chars().take(8192).collect(),
                notes: None,
                edits: vec![],
                actions: vec![],
            },
            Err(e) => bail!("Producer returned an invalid proposal ({e}). No edits applied."),
        };
        ensure!(
            reply.edits.len() <= 2048 && reply.message.len() <= 16384,
            "Response too large"
        );
        ensure!(
            !ask || reply.edits.is_empty(),
            "Producer tried to edit in Ask mode. Nothing was changed."
        );
        let mut p = source.clone();
        separate(&mut p);
        let mut changes = vec![];
        let mut touched = HashSet::new();
        let mut written_lanes = HashSet::new();
        let mut points_left = AUTOMATION_BUDGET;
        let mut new_tracks = vec![];
        let mut ids = Ids::new(&p);
        let mut apply = |index: usize, value: serde_json::Value| -> Result<()> {
            let mut edit = match Step::read(&value)? {
                Step::Basic(edit) => edit,
                Step::More(op) => {
                    ensure!(
                        scope.target.is_none(),
                        "Only notes in the locked clip can change"
                    );
                    changes.push(op.apply(&mut p, &ids, sampler)?);
                    p.validate()?;
                    ids.absorb(&p);
                    return Ok(());
                }
            };
            // From here on these are positions, not the model's IDs.
            match &mut edit {
                Edit::Patch { track, clip, .. }
                | Edit::Notes { track, clip, .. }
                | Edit::Repeat { track, clip, .. } => {
                    (*track, *clip) = ids.clip(&p, (*track, *clip))?
                }
                Edit::Sample(sampling::Part { track, .. })
                | Edit::Clip { track, .. }
                | Edit::Drums { track, .. }
                | Edit::Mix { track, .. } => *track = ids.track(&p, *track)?,
                Edit::Automation {
                    track: Some(track), ..
                } => *track = ids.track(&p, *track)?,
                _ => {}
            }
            if let Edit::Patch { track, clip, .. } | Edit::Notes { track, clip, .. } = &edit {
                let t = &p.tracks[*track];
                let id = t.clips[*clip].id.0;
                ensure!(
                    scope.target.is_none_or(|lock| lock == id),
                    "Edit outside the locked clip"
                );
                ensure!(
                    !scope.omitted.contains(&id),
                    "Read this clip with inspect notes before rewriting it"
                );
                ensure!(touched.insert(id), "Repeated rewrite of the same clip");
                ensure!(
                    t.sound != Sound::Audio,
                    "Choose a MIDI track to write notes"
                );
            } else {
                ensure!(
                    scope.target.is_none(),
                    "Only notes in the locked clip can change"
                );
            }
            let detail = match edit {
                Edit::Sample(part) => sampler.clip(source, &mut p, part)?,
                Edit::Track {
                    name,
                    sound,
                    bus,
                    empty,
                } => {
                    let label = if bus {
                        format!("New bus · {name}")
                    } else {
                        format!("New track · {name} ({})", sound.name())
                    };
                    let mut t = Track::new(&name, if bus { Sound::Audio } else { sound });
                    t.bus = bus;
                    if !bus && !empty {
                        new_tracks.push((index, t.id.0));
                    }
                    p.tracks.push(t);
                    label
                }
                Edit::Clip {
                    track,
                    name,
                    start,
                    length,
                    notes,
                } => {
                    let t = p.tracks.get_mut(track).context("Missing target track")?;
                    ensure!(
                        t.fits(start, length, None),
                        "No open space on {}. Edit the existing clip or use a new track.",
                        t.name
                    );
                    let label = format!(
                        "{} · {name} · bars {}–{} · {} notes",
                        t.name,
                        p.meter.bar_at(start),
                        p.meter.bar_before(start + length),
                        notes.len()
                    );
                    let mut c = Clip::new(&name, start, length);
                    c.notes = notes.into();
                    t.clips.push(c);
                    label
                }
                Edit::Patch {
                    track,
                    clip,
                    remove,
                    add,
                } => {
                    let t = p.tracks.get_mut(track).context("Missing patch track")?;
                    let c = t.clips.get_mut(clip).context("Missing patch clip")?;
                    let ids: HashSet<_> = remove.iter().copied().collect();
                    ensure!(
                        ids.len() == remove.len() && ids.iter().all(|&i| i < c.notes.len()),
                        "Invalid or repeated note ID"
                    );
                    let label = format!(
                        "{} / {} · bars {}–{} · remove {} · add {}",
                        t.name,
                        c.name,
                        p.meter.bar_at(c.start),
                        p.meter.bar_before(c.end()),
                        ids.len(),
                        add.len()
                    );
                    let mut index = 0;
                    c.notes.retain(|_| {
                        let keep = !ids.contains(&index);
                        index += 1;
                        keep
                    });
                    c.notes.extend(add);
                    label
                }
                Edit::Drums {
                    track,
                    name,
                    start,
                    lanes,
                } => {
                    let t = p.tracks.get_mut(track).context("Missing drum track")?;
                    ensure!(t.sound == Sound::Drums, "Step patterns need a drum track");
                    let c = grid(&name, start, lanes, &p.meter)?;
                    ensure!(
                        t.fits(start, c.length, None),
                        "No open space on {} for this drum pattern.",
                        t.name
                    );
                    let label = format!(
                        "{} / {name} · bars {}–{} · {} hits",
                        t.name,
                        p.meter.bar_at(start),
                        p.meter.bar_before(c.end()),
                        c.notes.len()
                    );
                    t.clips.push(c);
                    label
                }
                Edit::Repeat { track, clip, count } => {
                    ensure!((1..=32).contains(&count), "Repeat requires 1 to 32 copies");
                    let t = p.tracks.get_mut(track).context("Missing repeat track")?;
                    let source = t.clips.get(clip).context("Missing repeat clip")?;
                    let start = source.end();
                    let end = start + source.length * count as f32;
                    ensure!(
                        t.fits(start, source.length * count as f32, None),
                        "Repeat needs empty bars after the original"
                    );
                    ensure!(
                        source.notes.len() * count <= 100_000,
                        "Too many repeated notes"
                    );
                    let mut c = source.clone();
                    let label = format!(
                        "{} / {} · bars {}–{} · {count} copies",
                        t.name,
                        c.name,
                        p.meter.bar_at(start),
                        p.meter.bar_before(end)
                    );
                    for i in 0..count {
                        c.start = start + i as f32 * c.length;
                        c.id = ObjectId::new();
                        t.clips.push(c.clone());
                    }
                    label
                }
                Edit::Notes { track, clip, notes } => {
                    let track_name = p.tracks.get(track).context("Missing track")?.name.clone();
                    let c = p
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.clips.get_mut(clip))
                        .context("Missing target clip")?;
                    let label = format!(
                        "{} · {track_name} / {} · bars {}–{} · replace {} notes with {}",
                        track + 1,
                        c.name,
                        p.meter.bar_at(c.start),
                        p.meter.bar_before(c.end()),
                        c.notes.len(),
                        notes.len()
                    );
                    c.notes = notes.into();
                    label
                }
                Edit::Automation {
                    track,
                    target,
                    points,
                } => {
                    let master;
                    let t = match track {
                        Some(i) => p.tracks.get(i).context("Missing automation track")?,
                        None => {
                            master = p.master_track();
                            &master
                        }
                    };
                    let (id, name) = (t.id.0, t.name.clone());
                    let target = target.resolve(t)?;
                    ensure!(
                        track.is_some() || target == AutomationTarget::Volume,
                        "Only the master's volume can be automated"
                    );
                    let points: Vec<AutomationPoint> = points.into_iter().map(Into::into).collect();
                    ensure!(
                        written_lanes.insert((id, target)),
                        "Repeated automation rewrite"
                    );
                    ensure!(
                        !scope.omitted_lanes.contains(&(id, target)),
                        "Read this lane with inspect automation before rewriting it"
                    );
                    ensure!(
                        (1..=POINTS_PER_EDIT).contains(&points.len())
                            && points.len() <= points_left,
                        "Too many or too few automation points"
                    );
                    points_left -= points.len();
                    ensure!(
                        points.windows(2).all(|pair| pair[0].beat < pair[1].beat)
                            && points.iter().all(|k| {
                                (0.0..=MAX_BEATS).contains(&k.beat)
                                    && target.range().contains(&k.value)
                            }),
                        "Invalid automation point order, time or value"
                    );
                    let start = points[0].beat;
                    let end = points[points.len() - 1].beat;
                    let label = format!(
                        "{} · {} automation · {} points · {} – {}",
                        name,
                        target.label(),
                        points.len(),
                        p.meter.place(start),
                        p.meter.place(end)
                    );
                    let lane = p
                        .lanes_mut(track.unwrap_or(MASTER))
                        .context("Missing automation track")?
                        .lane_mut(target);
                    ensure!(
                        !lane.bypass,
                        "Enable {} automation before editing it",
                        target.label()
                    );
                    // Restrict replacements to the proposed time span. Other
                    // points, other parameters and the mixer base stay intact.
                    let first = lane.points.partition_point(|k| k.beat < start);
                    let after = lane.points.partition_point(|k| k.beat <= end);
                    lane.points.splice(first..after, points);
                    label
                }
                Edit::Mix {
                    track,
                    volume_db,
                    pan,
                    cutoff,
                    drive,
                    delay,
                    space,
                } => {
                    let t = p.tracks.get_mut(track).context("Missing mixer channel")?;
                    let mut label = t.name.clone();
                    for (target, (key, src, dst)) in AutomationTarget::ALL.into_iter().zip([
                        ("dB", volume_db, &mut t.volume_db),
                        ("pan", pan, &mut t.pan),
                        ("Hz", cutoff, &mut t.cutoff),
                        ("drive", drive, &mut t.drive),
                        ("delay", delay, &mut t.delay),
                        ("space", space, &mut t.space),
                    ]) {
                        if let Some(x) = src {
                            ensure!(
                                !t.automation.active().any(|lane| lane.target == target),
                                "{} is automated on {}. Propose points instead.",
                                target.label(),
                                t.name
                            );
                            *dst = x;
                            label.push_str(&format!(" · {key} {x}"))
                        }
                    }
                    label
                }
                Edit::Meter {
                    bar,
                    numerator,
                    denominator,
                } => {
                    let signature = Signature::new(numerator, denominator);
                    p.set_meter(bar, Some(signature))?;
                    format!("Time signature · {signature} from bar {bar}")
                }
                Edit::Tempo { bpm } => {
                    ensure!(
                        p.samples.len() == source.samples.len(),
                        "Choose tempo before writing samples"
                    );
                    p.bpm = bpm;
                    format!("Tempo · {bpm} BPM")
                }
                Edit::Cue { start, text, lyric } => {
                    let label = format!("{} · {text}", p.meter.place(start));
                    p.cues.push(Cue::new(start, text, lyric));
                    label
                }
            };
            // Validate before any later operation can reuse values from an untrusted edit.
            p.validate()?;
            ids.absorb(&p);
            changes.push(detail);
            Ok(())
        };
        for (index, value) in reply.edits.into_iter().enumerate() {
            apply(index, value).map_err(|e| anyhow::anyhow!("edit[{index}]: {e:#}"))?;
        }
        for (index, id) in new_tracks {
            ensure!(
                p.tracks.iter().filter(|t| t.id.0 == id).all(|t| t
                    .clips
                    .iter()
                    .any(|c| c.sample.is_some() || !c.notes.is_empty())),
                "edit[{index}]: New tracks need a playable clip, or empty:true to record on"
            );
        }
        crate::edit::sync_links(source, &mut p);
        if source.tracks.is_empty() && !p.tracks.is_empty() {
            p.loop_end = p.beats()
        }
        sampler.credit(&mut p);
        p.validate()?;
        for action in &reply.actions {
            action.validate(&p)?;
        }
        Ok(Self {
            base: source.clone(),
            project: p,
            message: reply.message,
            changes,
            notes: reply.notes,
            checks: vec![],
            actions: reply
                .actions
                .into_iter()
                .filter(|a| !ask || a.read_only())
                .collect(),
        })
    }
}

/// Additional editor focus is descriptive. Only an explicit clip lock limits edits.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorFocus {
    pub clips: std::collections::BTreeSet<(usize, usize)>,
    pub notes: std::collections::BTreeSet<usize>,
    pub range: Option<(f32, f32)>,
}

/// Captured per message so a later selection cannot retarget a queued instruction.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct MessageFocus {
    pub focus: EditorFocus,
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
    pub beat: f32,
    /// What was on screen, in one line.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screen: String,
    /// Human-readable summary captured when the message was sent or queued.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// Short description of the DAW selection attached to a message.
pub fn focus_label(
    project: &Project,
    focus: &EditorFocus,
    track: usize,
    clip: Option<usize>,
) -> String {
    let Some(t) = project.tracks.get(track) else {
        return String::new();
    };
    let meter = &project.meter;
    let bars = focus
        .range
        .map(|(a, b)| format!("Bars {}–{}", meter.bar_at(a), meter.bar_before(b)));
    let count =
        focus.clips.len() + usize::from(clip.is_some_and(|j| !focus.clips.contains(&(track, j))));
    let mut parts = Vec::new();
    if let Some(bars) = bars {
        parts.push(bars);
    }
    if count > 1 {
        parts.push(format!("{count} clips"));
    } else if let Some((i, j)) = clip
        .map(|j| (track, j))
        .or_else(|| focus.clips.first().copied())
        && let Some(track) = project.tracks.get(i)
        && let Some(c) = track.clips.get(j)
    {
        parts.push(format!("{} · {}", track.name, c.name));
    }
    if focus.notes.len() > 1 {
        parts.push(format!("{} notes", focus.notes.len()));
    }
    if parts.is_empty() {
        parts.push(t.name.clone());
    }
    parts.join(" · ")
}

#[derive(Clone)]
pub struct Request {
    pub attachments: Vec<attachments::File>,
    pub focus: EditorFocus,
    pub project: Project,
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
    pub skills: Skills,
    pub beat: f32,
    /// What was on screen, in one line.
    pub screen: String,
    pub audio: bool,
    pub ask: bool,
    pub prompt: String,
    pub history: Vec<(String, String)>,
    /// Lets the provider's client continue where this thread left off.
    pub conversation: Option<crate::providers::Conversation>,
}
