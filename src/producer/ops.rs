//! The Producer's editing vocabulary beyond basic notes and mixing. Each
//! operation resolves IDs that stay fixed for one response, then calls the same
//! `edit` functions as the interface. [`Op`] is the schema, [`Op::apply`] the
//! behaviour.
use super::sampling::Sampler as Tools;
use super::*;
use crate::{
    audio,
    dsp::{analysis, repair, tune},
    edit::{self, ClipId},
    editor::tools,
    files::Sample,
    plugins,
};
use serde_json::Value;
use std::sync::Arc;

mod ids;
pub(super) use ids::{Ids, separate};
mod schema;
use schema::*;
pub(super) use schema::{Knot, Lane, Op};
#[cfg(test)]
mod tests;

/// Sets only the named fields. Null removes a section.
fn merge(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                merge(base.entry(key).or_insert(Value::Null), value)
            }
        }
        (base, patch) => *base = patch,
    }
}
fn patched<T: serde::Serialize + serde::de::DeserializeOwned>(old: &T, set: Value) -> Result<T> {
    ensure!(set.is_object() || set.is_null(), "Use an object for set");
    let mut value = serde_json::to_value(old)?;
    if set.is_object() {
        merge(&mut value, set)
    }
    Ok(serde_json::from_value(value)?)
}

/// A built-in instrument's sound by a preset's name, or with some fields changed.
fn toned(t: &Track, set: &Value) -> Result<Tone> {
    let plain = Tone::of(t.sound).context("This instrument has no sound controls")?;
    let Some(name) = set.as_str() else {
        return patched(&t.tone.unwrap_or(plain), set.clone());
    };
    let known = || Tone::presets(t.sound).map(|p| p.0);
    Tone::presets(t.sound)
        .find(|p| p.0.eq_ignore_ascii_case(name))
        .map(|p| p.1)
        .with_context(|| {
            let known = known().collect::<Vec<_>>().join(", ");
            format!("{} has these presets: {known}", t.sound.name())
        })
}

/// Adds a derived recording at the source's own rate.
fn store(p: &mut Project, frames: Vec<[f32; 2]>, rate: u32) -> Result<usize> {
    p.samples.push(Sample::from_frames(frames, rate)?);
    Ok(p.samples.len() - 1)
}
/// Clips alone, without their channel, over a range of the song.
pub(super) fn dry(
    p: &Project,
    clips: &[&Clip],
    from: f32,
    to: f32,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<[f32; 2]>> {
    let mut song = p.clone();
    let mut t = Track::new("", Sound::Audio);
    t.volume_db = 0.;
    for c in clips {
        let mut c = (*c).clone();
        c.muted = false;
        t.clips.push(c);
    }
    song.tracks = vec![t];
    song.master_fx = ChannelFx::default();
    audio::render_range(&song, from, to, None, false, cancel)
}
fn source_index(p: &mut Project, tools: &mut Tools<'_>, source: &str) -> Result<usize> {
    let (sample, _) = tools.find(&p.samples, source)?;
    if let Some(i) = p.samples.iter().position(|s| Arc::ptr_eq(s, &sample)) {
        return Ok(i);
    }
    p.samples.push(sample);
    Ok(p.samples.len() - 1)
}

fn pick(p: &Project, ids: &Ids, pick: &Pick, kind: Kind) -> Result<Vec<ClipId>> {
    let list = match pick {
        Pick::List(list) => list
            .iter()
            .map(|&id| ids.clip(p, id))
            .collect::<Result<Vec<_>>>()?,
        Pick::Where(f) => {
            let tracks = match &f.tracks {
                Some(v) => ids.tracks(p, v)?,
                None => (0..p.tracks.len()).collect(),
            };
            let name = f.name.as_ref().map(|n| n.to_lowercase());
            let matches = |c: &Clip| {
                c.end() > f.from
                    && f.to.is_none_or(|to| c.start < to)
                    && name
                        .as_ref()
                        .is_none_or(|n| c.name.to_lowercase().contains(n))
                    && match kind {
                        Kind::Any => true,
                        Kind::Midi => c.sample.is_none(),
                        Kind::Audio => c.sample.is_some(),
                    }
            };
            tracks
                .into_iter()
                .flat_map(|i| {
                    let clips = p.tracks[i].clips.iter().enumerate();
                    clips
                        .filter(|(_, c)| matches(c))
                        .map(move |(j, _)| (i, j))
                        .collect::<Vec<_>>()
                })
                .collect()
        }
    };
    ensure!(!list.is_empty(), "No clips match");
    Ok(list)
}
/// Names the target before an edit can move or remove it.
fn named(p: &Project, list: &[ClipId]) -> String {
    let (i, j) = list[0];
    let t = &p.tracks[i];
    let more = match list.len() {
        1 => String::new(),
        n => format!(" + {}", n - 1),
    };
    format!("{} / {}{more}", t.name, t.clips[j].name)
}
fn channels(p: &Project, list: &[usize]) -> String {
    list.iter()
        .map(|&i| p.tracks[i].name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
fn combined(label: &str, report: &crate::versions::Report) -> String {
    let summary = report.summary();
    if summary.is_empty() {
        label.into()
    } else {
        format!("{label} · {summary}")
    }
}

impl Op {
    pub fn apply(self, p: &mut Project, ids: &Ids, tools: &mut Tools<'_>) -> Result<String> {
        let before = p.samples.len();
        let label = self.edit(p, ids, tools)?;
        if p.samples.len() != before {
            sampling::room(p)?
        }
        Ok(label)
    }
    fn edit(self, p: &mut Project, ids: &Ids, tools: &mut Tools<'_>) -> Result<String> {
        use Kind::*;
        let cancel = tools.cancel;
        // One call on the picked clips, labelled with their names.
        macro_rules! on {
            ($clips:expr, $kind:expr, |$list:ident| $call:expr) => {{
                let list = pick(p, ids, &$clips, $kind)?;
                let name = named(p, &list);
                let $list = &list[..];
                format!("{name} · {}", $call?)
            }};
        }
        Ok(match self {
            Op::Song {
                name,
                key,
                swing,
                master_db,
                bounds,
                repeat,
            } => {
                let mut label = vec![];
                if let Some(name) = name {
                    label.push(format!("Name · {name}"));
                    p.name = name;
                }
                if let Some(key) = key {
                    edit::key(p, 0., Some(&key))?;
                    label.push(key);
                }
                if let Some(swing) = swing {
                    p.swing = swing;
                    label.push(format!("Swing {:.0}%", swing * 100.));
                }
                if let Some(db) = master_db {
                    p.master_db = db;
                    label.push(format!("Master {db:.1} dB"));
                }
                if let Some((a, b)) = bounds {
                    let on = p.repeat;
                    edit::set_loop(p, a, b, on)?;
                    label.push("Loop bounds".into());
                }
                if let Some(on) = repeat {
                    p.repeat = on;
                    label.push(format!("Loop {}", if on { "on" } else { "off" }));
                }
                ensure!(!label.is_empty(), "Name a song setting to change");
                label.join(" · ")
            }
            Op::TempoChange {
                start,
                bpm,
                ramp,
                follow,
            } => {
                let label = edit::tempo(p, start, bpm, ramp, follow)?;
                match bpm {
                    Some(bpm) => format!("{label} · {bpm} BPM"),
                    None => label,
                }
            }
            Op::KeyChange { start, key } => {
                let label = edit::key(p, start, key.as_deref())?;
                match key {
                    Some(key) => format!("{label} · {key}"),
                    None => label,
                }
            }
            Op::TrackSet {
                tracks,
                name,
                sound,
                tone,
                mute,
                solo,
                disabled,
                folder,
                color,
                swing,
            } => {
                let list = ids.tracks(p, &tracks)?;
                let label = format!("{} · Track settings", channels(p, &list));
                ensure!(
                    name.is_none() || list.len() == 1,
                    "Rename one track at a time"
                );
                for i in list {
                    if let Some(name) = &name {
                        edit::rename_track(p, i, name)?;
                    }
                    if let Some(sound) = sound {
                        edit::sound(p, i, sound)?;
                    }
                    if let Some(tone) = &tone {
                        let next = tone.as_ref().map(|v| toned(&p.tracks[i], v)).transpose()?;
                        edit::tone(p, i, next)?;
                    }
                    let t = &mut p.tracks[i];
                    t.mute = mute.unwrap_or(t.mute);
                    t.solo = solo.unwrap_or(t.solo);
                    t.disabled = disabled.unwrap_or(t.disabled);
                    t.swing = swing.unwrap_or(t.swing);
                    t.tint = color.unwrap_or(t.tint);
                    if let Some(folder) = &folder {
                        t.folder = folder.clone()
                    }
                }
                label
            }
            Op::TrackDelete { tracks } => {
                let list = ids.tracks(p, &tracks)?;
                let name = channels(p, &list);
                edit::delete_tracks(p, &list)?;
                format!("Deleted {name}")
            }
            Op::TrackDuplicate { tracks, clips } => {
                let list = ids.tracks(p, &tracks)?;
                let name = channels(p, &list);
                edit::duplicate_tracks(p, &list, clips)?;
                format!("Duplicated {name}")
            }
            Op::TrackOrder { tracks } => {
                // Tracks left out keep their relative order after the named ones.
                let mut order = ids.tracks(p, &tracks)?;
                let rest: Vec<_> = (0..p.tracks.len()).filter(|i| !order.contains(i)).collect();
                order.extend(rest);
                edit::reorder_tracks(p, &order)?
            }
            Op::Route {
                track,
                output,
                send_a,
                send_a_level,
                send_b,
                send_b_level,
                sends,
                duck,
                duck_amount,
                duck_release,
            } => {
                let i = ids.track(p, track)?;
                let at = |dest: Option<usize>| dest.map(|d| ids.track(p, d)).transpose();
                let mut r = p.tracks[i].routing;
                if let Some(dest) = output {
                    r.output = at(dest)?
                }
                if let Some(list) = sends {
                    ensure!(list.len() <= SENDS, "A channel has up to {SENDS} sends");
                    r.sends = crate::model::Routing::default().sends;
                    for (slot, (dest, level)) in r.sends.iter_mut().zip(list) {
                        *slot = (at(dest)?, level);
                    }
                }
                for (n, dest, level) in [(0, send_a, send_a_level), (1, send_b, send_b_level)] {
                    if let Some(dest) = dest {
                        r.sends[n].0 = at(dest)?
                    }
                    if let Some(level) = level {
                        r.sends[n].1 = level
                    }
                }
                if let Some(source) = duck {
                    r.duck = at(source)?
                }
                r.amount = duck_amount.unwrap_or(r.amount);
                r.release = duck_release.unwrap_or(r.release);
                p.tracks[i].routing = r;
                ensure!(
                    p.order().is_some(),
                    "Output and sends go to buses, levels run 0 to 1 and paths cannot loop"
                );
                format!("{} · Routing", p.tracks[i].name)
            }
            Op::Fx { track, set } => {
                let label = set
                    .as_object()
                    .map(|m| m.keys().map(|k| k.replace('_', " ")).collect::<Vec<_>>())
                    .unwrap_or_default()
                    .join(", ");
                let (name, fx) = match track {
                    Some(id) => {
                        let i = ids.track(p, id)?;
                        let t = &mut p.tracks[i];
                        (t.name.as_str(), &mut t.fx)
                    }
                    None => ("Master", &mut p.master_fx),
                };
                *fx = patched(fx, set)?;
                fx.validate()?;
                format!("{name} · {label}")
            }
            Op::PluginAdd { track, name, at } => {
                let i = ids.track(p, track)?;
                let entry = plugins::approved()
                    .into_iter()
                    .find(|e| e.name.eq_ignore_ascii_case(name.trim()))
                    .context("Choose a plug-in from the installed list")?;
                let t = &mut p.tracks[i];
                let played = t.inserts.first().is_some_and(|s| s.instrument);
                if entry.instrument {
                    // A new instrument replaces the old one.
                    if played {
                        t.inserts.remove(0);
                    }
                    t.inserts.insert(0, entry.slot());
                } else {
                    let at = at.unwrap_or(t.inserts.len());
                    let at = at.clamp(usize::from(played), t.inserts.len());
                    t.inserts.insert(at, entry.slot());
                }
                plugins::validate(t)?;
                format!("{} · Added {}", t.name, entry.name)
            }
            Op::PluginSet {
                track,
                insert,
                bypass,
                to,
                params,
            } => {
                let i = ids.track(p, track)?;
                let t = &mut p.tracks[i];
                let slot = t.inserts.get_mut(insert).context("Missing plug-in")?;
                slot.bypass = bypass.unwrap_or(slot.bypass);
                for (name, value) in &params {
                    ensure!(
                        (0.0..=1.).contains(value),
                        "Plug-in parameters are normalized, 0 to 1"
                    );
                    let id = knob(slot, name)?;
                    slot.set(id, *value);
                }
                let label = format!("{} · {} settings", t.name, slot.name);
                if let Some(to) = to {
                    ensure!(to < t.inserts.len(), "Missing plug-in position");
                    let slot = t.inserts.remove(insert);
                    t.inserts.insert(to, slot);
                }
                plugins::validate(t)?;
                label
            }
            Op::PluginRemove { track, insert } => {
                let i = ids.track(p, track)?;
                let t = &mut p.tracks[i];
                ensure!(insert < t.inserts.len(), "Missing plug-in");
                let slot = t.inserts.remove(insert);
                t.automation.0.retain(
                    |l| !matches!(l.target, AutomationTarget::Plugin(id, _) if id.0 == slot.id.0),
                );
                format!("{} · Removed {}", t.name, slot.name)
            }
            Op::Freeze { tracks, on } => {
                let list = ids.tracks(p, &tracks)?;
                let name = channels(p, &list);
                for i in list {
                    if on {
                        ensure!(!p.tracks[i].bus, "Freeze the tracks that feed a bus");
                        let mut live = p.clone();
                        live.tracks[i].frozen = None;
                        let frames = audio::render_track(&live, i, cancel)?;
                        edit::freeze(p, i, frames)?;
                    } else {
                        edit::unfreeze(p, i)?;
                    }
                }
                format!("{name} · {}", if on { "Frozen" } else { "Unfrozen" })
            }
            Op::Bounce {
                tracks,
                name,
                from,
                to,
                mute_sources,
            } => {
                let list = ids.tracks(p, &tracks)?;
                let from = from.unwrap_or(0.);
                let to = to.unwrap_or_else(|| p.beats());
                let frames = audio::render_range(p, from, to, Some(&list), false, cancel)?;
                let label = edit::bounce(p, &list, &name, from, frames)?;
                p.tracks.last_mut().unwrap().volume_db = 0.;
                if mute_sources {
                    for i in list {
                        p.tracks[i].mute = true
                    }
                }
                format!("{name} · {label}")
            }
            Op::LaneSet {
                track,
                target,
                bypass,
                delete,
                thin,
            } => {
                let track = track.map(|t| ids.track(p, t)).transpose()?;
                let (i, target, name) = target.find(p, track)?;
                ensure!(
                    delete || bypass.is_some() || thin.is_some(),
                    "Give bypass, delete or thin"
                );
                let mut label = String::new();
                if let Some(tolerance) = thin {
                    label = edit::thin_lane(p, i, target, tolerance)?
                }
                if delete || bypass.is_some() {
                    label = edit::edit_lane(p, i, target, bypass.filter(|_| !delete))?
                }
                format!("{name} · {} · {label}", target.label())
            }
            Op::LaneMove {
                track,
                target,
                to_track,
                from,
                to,
                at,
                time_scale,
                value_scale,
                offset,
                copy,
            } => {
                let track = track.map(|t| ids.track(p, t)).transpose()?;
                let (i, target, mut name) = target.find(p, track)?;
                let mut dest = i;
                if let Some(t) = to_track {
                    dest = ids.track(p, t)?;
                    name = p.tracks[dest].name.clone();
                }
                let x = edit::LaneTransform {
                    range: from..to,
                    at,
                    time_scale,
                    value_scale,
                    offset,
                    copy,
                };
                let label = edit::transform_lane(p, i, dest, target, x)?;
                format!("{name} · {} · {label}", target.label())
            }
            Op::SectionCopy {
                tracks,
                from,
                to,
                at,
                insert,
                cut,
            } => {
                let list = ids.any_tracks(p, &tracks)?;
                let section = if cut {
                    edit::cut_section(p, &list, from, to, false)?
                } else {
                    edit::copy_section(p, &list, from, to)?
                };
                edit::paste_section(p, &list, at, &section, insert)?
            }
            Op::SectionDelete {
                tracks,
                from,
                to,
                close,
            } => {
                let list = ids.any_tracks(p, &tracks)?;
                edit::delete_section(p, &list, from, to, close)?
            }
            Op::Bars { bar, count } => edit::ripple_bars(p, bar, count)?,
            Op::ClipSet(set) => {
                let list = pick(p, ids, &set.clips, Any)?;
                let name = named(p, &list);
                set.apply(p, &list)?;
                format!("{name} · Clip settings")
            }
            Op::ClipMove {
                clips,
                track,
                start,
                by,
                copy,
            } => {
                let list = pick(p, ids, &clips, Any)?;
                let name = named(p, &list);
                let to = track.map_or(Ok(list[0].0), |t| ids.track(p, t))?;
                let old = p.tracks[list[0].0].clips[list[0].1].start;
                let at = start.unwrap_or(old) + by.unwrap_or(0.);
                let label = edit::move_clips(p, &list, false, to, at, copy)?;
                format!("{name} · {label}")
            }
            Op::ClipDelete { clips } => on!(clips, Any, |c| edit::delete_clips(p, c, false)),
            Op::ClipTrim { clips, from, to } => {
                on!(clips, Any, |c| edit::trim_clips(p, c, false, from, to))
            }
            Op::ClipResize { clips, edge, by } => {
                let start = matches!(edge, Edge::Start);
                on!(clips, Any, |c| edit::resize_clips(p, c, false, start, by))
            }
            Op::ClipSplit { clips, at } => {
                on!(clips, Any, |c| edit::split_clips(p, c, false, &at))
            }
            Op::ClipJoin { clips } => {
                let list = pick(p, ids, &clips, Any)?;
                let name = named(p, &list);
                let chosen: Vec<_> = list.iter().map(|&(i, j)| &p.tracks[i].clips[j]).collect();
                let frames = if chosen[0].sample.is_some() {
                    let from = chosen.iter().map(|c| c.start).fold(MAX_BEATS, f32::min);
                    let to = chosen.iter().map(|c| c.end()).fold(0., f32::max);
                    Some(dry(p, &chosen, from, to, cancel)?)
                } else {
                    None
                };
                format!("{name} · {}", edit::glue(p, &list, frames)?)
            }
            Op::ClipLink { clips, on } => on!(clips, Any, |c| if on {
                edit::link(p, c)
            } else {
                edit::make_unique(p, c)
            }),
            Op::ClipGroup { clips, on } => on!(clips, Any, |c| edit::group(p, c, on)),
            Op::Fit { clips, beats, bars } => match (beats, bars) {
                (Some(beats), None) => on!(clips, Audio, |c| edit::fit_beats(p, c, beats)),
                (None, Some(bars)) => on!(clips, Audio, |c| edit::fit_bars(p, c, bars)),
                _ => bail!("Give either beats or bars"),
            },
            Op::Warp {
                track,
                clip,
                markers,
                beats_at,
            } => {
                let id = ids.clip(p, (track, clip))?;
                let name = named(p, &[id]);
                if let Some(markers) = markers {
                    let c = &mut p.tracks[id.0].clips[id.1];
                    ensure!(c.sample.is_some(), "Choose an audio clip");
                    c.time.markers = markers
                        .into_iter()
                        .map(|(source, beat)| WarpMarker { source, beat })
                        .collect::<Vec<_>>()
                        .into();
                    format!("{name} · {} warp markers", c.time.markers.len())
                } else {
                    format!("{name} · {}", edit::warp_tempo(p, id, beats_at.as_deref())?)
                }
            }
            Op::QuantizeAudio {
                clips,
                guide,
                grid,
                strength,
                swing,
            } => {
                let list = pick(p, ids, &clips, Audio)?;
                let name = named(p, &list);
                let guide = guide.map_or(Ok(list[0]), |g| ids.clip(p, g))?;
                let label = edit::quantize_audio(p, &list, guide, grid, strength, swing)?;
                format!("{name} · {label}")
            }
            Op::Align { clips, guide } => {
                let guide = ids.clip(p, guide)?;
                let list = pick(p, ids, &clips, Audio)?;
                let name = named(p, &list);
                for id in list {
                    if id != guide {
                        align(p, id, guide, cancel)?
                    }
                }
                format!("{name} · Aligned to the guide")
            }
            Op::Crossfade {
                left,
                right,
                seconds,
            } => {
                let (a, b) = (ids.clip(p, left)?, ids.clip(p, right)?);
                let name = named(p, &[a, b]);
                format!("{name} · {}", edit::crossfade(p, a, b, seconds)?)
            }
            Op::Normalize { clips, db, lufs } => {
                on!(clips, Audio, |c| edit::normalize(p, c, db, lufs))
            }
            Op::StripSilence { clips, db, min } => {
                on!(clips, Audio, |c| edit::strip_silence(
                    p, c, db, min, 0.03, 0.01
                ))
            }
            Op::Repair {
                clips,
                kind,
                amount,
                noise,
                hz,
            } => {
                let list = pick(p, ids, &clips, Audio)?;
                let name = named(p, &list);
                let amount = amount.unwrap_or(0.5);
                ensure!(
                    (0.0..=1.).contains(&amount),
                    "Use a repair amount from 0 to 1"
                );
                // Clips cut from one recording share the repaired copy.
                let mut done = BTreeMap::new();
                let k = p.clock();
                for (i, j) in list {
                    let c = &p.tracks[i].clips[j];
                    let old = c.sample.context("Choose recorded audio")?;
                    let noise = noise.map(|(a, b)| {
                        let at = |beat| edit::clips::source(&k, c, beat).max(0.);
                        (at(a), at(b))
                    });
                    if let std::collections::btree_map::Entry::Vacant(slot) = done.entry(old) {
                        let s = p.samples[old].clone();
                        let frames = clean(kind, &s, amount, noise, hz, cancel)?;
                        slot.insert(store(p, frames, s.rate)?);
                    }
                    p.tracks[i].clips[j].sample = Some(done[&old]);
                }
                format!("{name} · {}", kind.label())
            }
            Op::Tune {
                clips,
                key,
                guide,
                strength,
                glide_ms,
                vibrato,
                formant,
            } => {
                let list = pick(p, ids, &clips, Audio)?;
                let name = named(p, &list);
                let guide = guide.map(|g| ids.clip(p, g)).transpose()?;
                let k = p.clock();
                for (i, j) in list {
                    let c = p.tracks[i].clips[j].clone();
                    let s = p.samples[c.sample.context("Choose recorded audio")?].clone();
                    let key = key.as_deref().unwrap_or_else(|| p.key_at(c.start));
                    let classes = if key.eq_ignore_ascii_case("chromatic") {
                        [true; 12]
                    } else {
                        tools::scale(key).context("Use a key such as F# minor, or chromatic")?
                    };
                    let mut notes = vec![];
                    if let Some((a, b)) = guide {
                        let g = &p.tracks[a].clips[b];
                        ensure!(
                            g.sample.is_none() && !c.reverse,
                            "Guide forward audio with a MIDI melody"
                        );
                        let at = |beat| edit::clips::source(&k, &c, g.start + beat);
                        for n in &g.notes {
                            notes.push((at(n.start), at(n.start + n.duration), n.pitch.into()))
                        }
                    }
                    let settings = tune::Tuning {
                        classes,
                        strength,
                        glide_ms: glide_ms.unwrap_or(40.),
                        vibrato,
                        formant,
                        notes,
                    };
                    let frames =
                        tune::tune(&s.frames, s.rate, &settings, cancel).context("Cancelled")?;
                    p.tracks[i].clips[j].sample = Some(store(p, frames, s.rate)?);
                }
                format!("{name} · Tuned")
            }
            Op::Stems { track, clip } => {
                let (i, j) = ids.clip(p, (track, clip))?;
                let c = p.tracks[i].clips[j].clone();
                let s = p.samples[c.sample.context("Choose recorded audio")?].clone();
                let stems = crate::stems::split(&s.frames, s.rate, cancel, &|_| {})?;
                let plain_clip = c.offset == 0.
                    && !c.reverse
                    && !c.repeat
                    && c.semitones == 0.
                    && c.loop_region.is_none()
                    && c.time.is_default()
                    && c.fade_in == 0.
                    && c.fade_out == 0.;
                for (part, frames) in [
                    ("Drums", stems.drums),
                    ("Bass", stems.bass),
                    ("Vocals", stems.vocals),
                    ("Other", stems.other),
                ] {
                    let mut t = Track::new(&format!("{} {part}", c.name), Sound::Audio);
                    let from = &p.tracks[i];
                    t.volume_db = from.volume_db;
                    t.pan = from.pan;
                    t.folder = from.folder.clone();
                    if plain_clip {
                        let mut clips = edit::print::store_clips(p, part, c.start, s.rate, frames)?;
                        for out in &mut clips {
                            out.gain_db = c.gain_db;
                            out.tint = c.tint;
                        }
                        t.clips = clips.into();
                    } else {
                        let mut copy = c.clone();
                        copy.id = ObjectId::new();
                        copy.name = part.into();
                        copy.link = None;
                        copy.group = None;
                        copy.takes = Default::default();
                        copy.sample = Some(crate::files::push_or_reuse(
                            p,
                            Sample::from_frames(frames, s.rate)?,
                        ));
                        t.clips.push(copy);
                    }
                    p.tracks.push(t);
                }
                p.tracks[i].clips[j].muted = true;
                format!("{} · Split into four stems with BS-RoFormer", c.name)
            }
            Op::Place {
                source,
                name,
                start,
                track,
                gain_db,
            } => {
                let index = source_index(p, tools, &source)?;
                let clock = p.clock();
                let end = clock.seconds(start.into()) + f64::from(p.samples[index].seconds());
                let length = (clock.beat(end) as f32 - start).max(0.01);
                let i = match track {
                    Some(id) => ids.track(p, id)?,
                    None => {
                        p.tracks.push(Track::new(&name, Sound::Audio));
                        p.tracks.len() - 1
                    }
                };
                let t = &mut p.tracks[i];
                ensure!(t.sound == Sound::Audio, "Recordings need an audio track");
                room(t, &p.meter, start, length)?;
                let mut c = Clip::new(&name, start, length);
                c.sample = Some(index);
                c.gain_db = gain_db.unwrap_or(0.);
                t.clips.push(c);
                format!("{} / {name} · Placed a recording", t.name)
            }
            Op::ReplaceAudio { clips, source } => {
                let index = source_index(p, tools, &source)?;
                on!(clips, Audio, |c| edit::replace_audio(p, c, index))
            }
            Op::Takes { clips } => on!(clips, Audio, |c| edit::collect_takes(p, c)),
            Op::Take {
                track,
                clip,
                take,
                from,
                to,
                rating,
                delete,
            } => {
                let id = ids.clip(p, (track, clip))?;
                let name = named(p, &[id]);
                let label = match (from, to) {
                    (Some(a), Some(b)) => edit::comp(p, id, take, a, b)?,
                    _ if delete => edit::edit_take(p, id, take, None)?,
                    _ if rating.is_some() => edit::edit_take(p, id, take, rating)?,
                    _ => edit::choose_take(p, id, take)?,
                };
                format!("{name} · {label}")
            }
            Op::Quantize {
                clips,
                grid,
                strength,
                ends,
                swing,
            } => on!(clips, Midi, |c| edit::quantize(
                p, c, grid, strength, ends, swing
            )),
            Op::Humanize {
                clips,
                beats,
                velocity,
                seed,
            } => on!(clips, Midi, |c| edit::humanize(p, c, beats, velocity, seed)),
            Op::Transpose {
                clips,
                semitones,
                degrees,
            } => match (semitones, degrees) {
                (Some(n), None) => on!(clips, Midi, |c| edit::transpose(p, c, n, false)),
                (None, Some(n)) => on!(clips, Midi, |c| edit::transpose(p, c, n, true)),
                _ => bail!("Give either semitones or degrees"),
            },
            Op::Velocity {
                clips,
                scale,
                add,
                ramp,
                compress,
            } => {
                let list = pick(p, ids, &clips, Midi)?;
                let name = named(p, &list);
                let edits = [
                    scale.map(edit::Velocity::Scale),
                    add.map(edit::Velocity::Offset),
                    ramp.map(|(a, b)| edit::Velocity::Ramp(a, b)),
                    compress
                        .map(|(threshold, ratio)| edit::Velocity::Compress { threshold, ratio }),
                ];
                ensure!(
                    edits.iter().any(Option::is_some),
                    "Give scale, add, ramp or compress"
                );
                for e in edits.into_iter().flatten() {
                    edit::velocity(p, &list, e)?;
                }
                format!("{name} · Velocity")
            }
            Op::NoteLength {
                clips,
                scale,
                beats,
                style,
            } => {
                let length = match (scale, beats, style) {
                    (Some(x), None, None) => edit::Length::Scale(x),
                    (None, Some(x), None) => edit::Length::Fixed(x),
                    (None, None, Some(LengthStyle::Legato)) => edit::Length::Legato,
                    (None, None, Some(LengthStyle::Staccato)) => edit::Length::Staccato,
                    _ => bail!("Give one of scale, beats or style"),
                };
                on!(clips, Midi, |c| edit::note_length(p, c, length))
            }
            Op::ReverseNotes { clips } => on!(clips, Midi, |c| edit::reverse_notes(p, c)),
            Op::Invert { clips } => on!(clips, Midi, |c| edit::invert(p, c)),
            Op::SnapToKey { clips, key } => {
                let list = pick(p, ids, &clips, Midi)?;
                let name = named(p, &list);
                for &(i, j) in &list {
                    let start = p.tracks[i].clips[j].start;
                    let key = key.as_deref().unwrap_or_else(|| p.key_at(start));
                    let scale = tools::scale(key).context("Use a key such as F# minor")?;
                    edit::piano_edit(p, &[(i, j)], tools::Edit::Snap(scale))?;
                }
                format!("{name} · Snapped to key")
            }
            Op::Strum { clips, spacing } => {
                let e = tools::Edit::Strum { spacing };
                on!(clips, Midi, |c| edit::piano_edit(p, c, e))
            }
            Op::Arpeggiate {
                clips,
                direction,
                rate,
            } => {
                let direction = match direction {
                    Direction::Up => tools::Direction::Up,
                    Direction::Down => tools::Direction::Down,
                    Direction::UpDown => tools::Direction::UpDown,
                };
                let e = tools::Edit::Arpeggiate { direction, rate };
                on!(clips, Midi, |c| edit::piano_edit(p, c, e))
            }
            Op::GrooveExtract {
                track,
                clip,
                name,
                grid,
            } => {
                let id = ids.clip(p, (track, clip))?;
                format!("{name} · {}", edit::extract_groove(p, id, &name, grid)?)
            }
            Op::GrooveApply {
                clips,
                name,
                strength,
            } => on!(clips, Midi, |c| edit::apply_groove(p, c, &name, strength)),
            Op::Controls {
                clips,
                control,
                from,
                to,
                points,
            } => {
                let data: Vec<_> = points.into_iter().map(|b| b.point(control)).collect();
                on!(clips, Midi, |c| edit::controls(
                    p, c, control, from, to, &data
                ))
            }
            Op::Expression {
                track,
                clip,
                notes,
                set,
            } => {
                let id = ids.clip(p, (track, clip))?;
                let name = named(p, &[id]);
                for n in notes {
                    let old = p.tracks[id.0].clips[id.1]
                        .notes
                        .get(n)
                        .with_context(|| format!("There is no note {n}"))?
                        .expression;
                    edit::expression(p, id, &[n], patched(&old, set.clone())?)?;
                }
                format!("{name} · Expression")
            }
            Op::Keyswitches { track, keys } => {
                let i = ids.track(p, track)?;
                edit::keyswitches(p, i, keys)?
            }
            Op::ReplacePitch { from, to } => edit::replace_pitch(p, from, to)?,
            Op::Sampler {
                track,
                name,
                samples,
                set,
            } => {
                let i = ids.track(p, track)?;
                let (known, samples) = match samples {
                    Recordings::Each(list) => (None, list),
                    Recordings::Whole(source) => {
                        let played = p.tracks[i].clips.iter().flat_map(|c| c.notes.iter());
                        let (low, high) = played.fold((127, 0), |(low, high), n| {
                            (n.pitch.min(low), n.pitch.max(high))
                        });
                        let (low, high) = if low <= high { (low, high) } else { (36, 84) };
                        let (name, samples) = tools.instrument(&source, low, high)?;
                        (Some(name), samples)
                    }
                };
                if samples.is_empty() && set.is_null() {
                    p.tracks[i].sampler = None;
                    return Ok(format!("{} · Built-in voice", p.tracks[i].name));
                }
                if !samples.is_empty() {
                    let list = samples
                        .iter()
                        .map(|(source, root)| Ok((source_index(p, tools, source)?, *root)))
                        .collect::<Result<Vec<_>>>()?;
                    let name = match &name {
                        name if name.is_empty() => known.as_deref().unwrap_or("Sampler"),
                        name => name,
                    };
                    edit::sampler(p, i, name, &list)?;
                    // Recordings differ by 50 dB. One gain for all keeps a kit's balance.
                    let boost = list.iter().map(|(s, _)| p.samples[*s].boost());
                    let gain = (20. * boost.fold(16., f32::min).log10()).min(24.);
                    for zone in p.tracks[i].sampler.iter_mut().flat_map(|s| &mut s.zones) {
                        zone.gain_db = gain
                    }
                }
                let t = &mut p.tracks[i];
                let sampler = t.sampler.as_mut().context("This track has no sampler")?;
                **sampler = patched(&**sampler, set)?;
                format!("{} · Sampler · {} zones", t.name, sampler.zones.len())
            }
            Op::Zone { track, zone, set } => {
                let i = ids.track(p, track)?;
                let old = p.tracks[i]
                    .sampler
                    .as_ref()
                    .and_then(|s| s.zones.get(zone))
                    .context("Choose an existing sampler zone")?;
                let new = patched(old, set)?;
                edit::edit_zone(p, i, zone, new)?;
                format!("{} · Zone {zone}", p.tracks[i].name)
            }
            Op::Slice {
                track,
                clip,
                grid,
                seconds,
            } => {
                let id = ids.clip(p, (track, clip))?;
                let name = named(p, &[id]);
                let cuts = match (&grid, &seconds) {
                    (Some(g), None) => edit::Slices::Grid(*g),
                    (None, Some(s)) => edit::Slices::Seconds(s),
                    (None, None) => edit::Slices::Transients,
                    _ => bail!("Give either grid or seconds"),
                };
                format!("{name} · {}", edit::slice_sampler(p, id, cuts)?)
            }
            Op::CueSet {
                cue,
                start,
                text,
                lyric,
                singer,
                length,
                words,
            } => {
                let i = ids.cue(p, cue)?;
                let mut c = p.cues[i].clone();
                c.start = start.unwrap_or(c.start);
                c.lyric = lyric.unwrap_or(c.lyric);
                c.length = length.unwrap_or(c.length);
                c.singer = singer.unwrap_or(c.singer);
                if let Some(text) = text {
                    // Word timing belongs to the text it was made for.
                    if text != c.text {
                        c.words = Default::default()
                    }
                    c.text = text
                }
                if let Some(words) = words {
                    c.words = words.into()
                }
                let label = format!("{} · {}", p.meter.place(c.start), c.text);
                edit::edit_cue(p, Some(i), Some(c))?;
                label
            }
            Op::CueDelete { cues } => {
                let mut list = ids.cues(p, &cues)?;
                list.sort_unstable();
                list.dedup();
                for &i in list.iter().rev() {
                    edit::edit_cue(p, Some(i), None)?;
                }
                match list.len() {
                    1 => "Deleted a cue".into(),
                    n => format!("Deleted {n} cues"),
                }
            }
            Op::LyricTime {
                cue,
                syllables,
                length,
                grid,
                beats,
                melody,
                vocal,
            } => {
                let i = ids.cue(p, cue)?;
                let text = p.cues[i].text.clone();
                edit::lyrics::split_line(p, i, syllables)?;
                let label = match (beats, melody, vocal, length) {
                    (Some(b), ..) => edit::lyrics::taps(p, i, &b)?,
                    (_, Some(m), ..) => edit::lyrics::melody(p, i, ids.clip(p, m)?)?,
                    (_, _, Some(v), _) => edit::lyrics::vocal(p, i, ids.clip(p, v)?)?,
                    (.., Some(l)) => edit::lyrics::spread(p, i, l, grid)?,
                    _ => bail!("Give beats, melody, vocal or length"),
                };
                format!("{text} · {label}")
            }
            Op::LyricShift {
                cues,
                by,
                scale,
                grid,
            } => {
                let list = ids.cues(p, &cues)?;
                edit::lyrics::retime(p, &list, by, scale, grid)?
            }
            Op::LyricPaste { text, bar, bars } => edit::lyrics::paste_lines(p, &text, bar, bars)?,
            Op::LyricImport { format, text } => match format {
                LyricFile::Lrc => edit::lyrics::import_lrc(p, &text)?,
                LyricFile::Srt => edit::lyrics::import_srt(p, &text)?,
            },
            Op::ReplaceText { from, to } => {
                let label = edit::replace_text(p, &from, &to, true)?;
                format!("{label} · {from} → {to}")
            }
            Op::Restore { version, parts } => {
                let old = tools.repo()?.checkout(&version)?;
                if parts.is_empty() {
                    *p = old;
                    format!("Restored {version}")
                } else {
                    let (song, report) = crate::versions::cherry_pick(p, &old, &parts, p);
                    *p = song;
                    combined(&format!("Restored parts of {version}"), &report)
                }
            }
            Op::Merge { version } => {
                // A draft never writes history. The merge is one more change to accept.
                let (song, report) = tools.repo()?.merge_onto(&version, p)?;
                *p = song;
                combined(&format!("Merged {version}"), &report)
            }
            Op::Revert { version, parts } => {
                let (song, report) = tools.repo()?.revert_parts(&version, parts, p)?;
                *p = song;
                combined(&format!("Undid {version}"), &report)
            }
        })
    }
}

fn clean(
    kind: Repair,
    s: &Sample,
    amount: f32,
    noise: Option<(f32, f32)>,
    hz: Option<f32>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<[f32; 2]>> {
    let (x, rate) = (&s.frames[..], s.rate);
    let frames = match kind {
        Repair::Denoise => repair::denoise(x, rate, noise, amount, cancel).context("Cancelled")?,
        Repair::Declick => repair::declick(x, rate, amount),
        Repair::Declip => repair::declip(x),
        Repair::Dehum => repair::dehum(x, rate, hz),
        Repair::Deess => repair::deess(x, rate, amount),
        Repair::Debreath => repair::debreath(x, rate, amount * 24.),
        Repair::RemoveDc => repair::dc(x),
    };
    ensure!(!cancel(), "Cancelled");
    Ok(frames)
}

/// Follows a guide performance with warp markers on the take.
fn align(
    p: &mut Project,
    id: ClipId,
    guide: ClipId,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<()> {
    let c = p.tracks[id.0].clips[id.1].clone();
    let g = &p.tracks[guide.0].clips[guide.1];
    ensure!(
        g.sample.is_some() && !c.repeat,
        "Align unlooped audio to a recorded guide"
    );
    let take = dry(p, &[&c], c.start, c.end(), cancel)?;
    let lead = dry(p, &[g], c.start, c.end(), cancel)?;
    let k = p.clock();
    let start = k.seconds(c.start.into());
    let beat = |s: f32| k.beat(start + s as f64) as f32;
    let mut markers: Vec<WarpMarker> = vec![];
    for (from, to) in analysis::align(&take, audio::EXPORT_RATE, &lead, audio::EXPORT_RATE, cancel)
    {
        let m = WarpMarker {
            source: edit::clips::source(&k, &c, beat(from)),
            beat: beat(to) - c.start,
        };
        if markers
            .last()
            .is_none_or(|last| m.source > last.source + 0.002 && m.beat > last.beat + 0.002)
        {
            markers.push(m)
        }
    }
    ensure!(
        markers.len() >= 2,
        "The take and guide share no clear timing in that range"
    );
    p.tracks[id.0].clips[id.1].time.markers = markers.into();
    Ok(())
}

impl ClipSet {
    fn apply(self, p: &mut Project, list: &[ClipId]) -> Result<()> {
        if let Some(name) = &self.name {
            edit::rename_clips(p, list, false, name)?;
        }
        if let Some(on) = self.mute {
            edit::mute_clips(p, list, false, on)?;
        }
        if let Some(color) = self.color {
            edit::colour_clips(p, list, false, color)?;
        }
        if let Some(db) = self.gain_db {
            edit::set_gain(p, list, false, db)?;
        }
        if let Some(offset) = self.offset {
            edit::set_offset(p, list, false, offset)?;
        }
        if let Some(on) = self.reverse {
            edit::set_reverse(p, list, false, on)?;
        }
        if let Some(on) = self.repeat {
            edit::set_repeat(p, list, false, on)?;
        }
        if let Some(region) = self.loop_region {
            edit::set_loop_region(p, list, false, region)?;
        }
        if let Some(n) = self.semitones {
            edit::set_semitones(p, list, false, n)?;
        }
        let rate = self.stretch.is_some() || self.source_bpm.is_some();
        for &id in list {
            let c = &p.tracks[id.0].clips[id.1];
            let mut t = c.time.clone();
            if self.fade_in.is_some() || self.fade_out.is_some() {
                let head = self.fade_in.unwrap_or(c.fade_in);
                let tail = self.fade_out.unwrap_or(c.fade_out);
                edit::set_fades(p, &[id], false, head, tail)?;
            }
            if rate {
                // A new rate replaces the old one and any warp markers.
                t.markers = Default::default();
                t.source_bpm = self.source_bpm.flatten();
                t.stretch = self.stretch.unwrap_or(1.);
            }
            t.pitch = self.pitch.unwrap_or(t.pitch);
            t.formant = self.formant.unwrap_or(t.formant);
            t.mode = self.mode.unwrap_or(t.mode);
            if rate || self.pitch.is_some() || self.formant.is_some() || self.mode.is_some() {
                edit::set_treatment(p, &[id], false, t)?;
            }
        }
        Ok(())
    }
}
