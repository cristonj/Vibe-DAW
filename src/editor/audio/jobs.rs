use super::{
    work::{Reads, again, find, start, uids},
    *,
};
use crate::{
    dsp::{analysis, repair, separate, tune},
    files::Sample,
};
use anyhow::{Context as _, ensure};

/// The song with only these clips, and the beats they span.
fn excerpt(p: &Project, ids: &[edit::ClipId]) -> (Project, f32, f32) {
    let mut mix = p.clone();
    let (mut a, mut b) = (MAX_BEATS, 0_f32);
    for &(i, j) in ids {
        let c = &p.tracks[i].clips[j];
        a = a.min(c.start);
        b = b.max(c.end());
    }
    for (i, t) in mix.tracks.iter_mut().enumerate() {
        let mut j = 0;
        t.clips.retain(|_| {
            j += 1;
            ids.contains(&(i, j - 1))
        });
    }
    (mix, a, b)
}
/// Frames between two beats of the song.
fn length(p: &Project, a: f32, b: f32) -> f64 {
    p.clock().span(a.into(), b.into()) * f64::from(crate::audio::EXPORT_RATE)
}
pub(crate) fn render(s: &Studio, ids: Vec<edit::ClipId>, bounce: bool) {
    if ids.is_empty() {
        return;
    }
    let clips = uids(s, &ids);
    let mut tracks: Vec<_> = ids
        .iter()
        .map(|id| s.project.tracks[id.0].channel_id())
        .collect();
    tracks.sort_unstable();
    tracks.dedup();
    let label = if bounce {
        "Bouncing clips"
    } else {
        "Consolidating clips"
    };
    let reads = Reads::Mix(tracks, Some(clips.clone()));
    let again = again(move |s| render(s, find(s, &clips), bounce));
    start(s, label, reads, again, move |p, progress| {
        if !bounce {
            // One render per track keeps every part on a channel of its own.
            let mut by_track = std::collections::BTreeMap::<usize, Vec<edit::ClipId>>::new();
            for &id in &ids {
                by_track.entry(id.0).or_default().push(id);
            }
            let count = by_track.len();
            let mut done = String::new();
            for (n, (i, ids)) in by_track.into_iter().enumerate() {
                let step = |n: usize| 0.95 * n as f64 / count as f64;
                let (mix, a, b) = excerpt(p, &ids);
                let part = progress.part(step(n), step(n + 1));
                let stop = part.frames(length(p, a, b));
                let frames = crate::audio::render_range(&mix, a, b, Some(&[i]), false, &stop)?;
                done = edit::consolidate(p, &ids, frames)?;
            }
            return Ok(if count == 1 {
                done
            } else {
                format!("Consolidated clips on {count} tracks")
            });
        }
        let mut tracks: Vec<_> = ids.iter().map(|id| id.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let (mix, a, b) = excerpt(p, &ids);
        let stop = progress.part(0., 0.95).frames(length(p, a, b));
        let frames = crate::audio::render_range(&mix, a, b, Some(&tracks), false, &stop)?;
        edit::bounce(p, &tracks, "Bounce", a, frames)
    });
}
pub(crate) fn export(s: &mut Studio, a: f32, b: f32) {
    let dialog = picker::Dialog::save("Selection.wav").filter("WAV", &["wav"]);
    s.ask_path(dialog, move |s, path| {
        export_to(s, path, a, b);
        Ok(())
    });
}
fn export_to(s: &Studio, path: std::path::PathBuf, a: f32, b: f32) {
    let target = path.clone();
    let again = again(move |s| export_to(s, target.clone(), a, b));
    start(
        s,
        "Exporting selection",
        Reads::Nothing,
        again,
        move |p, progress| {
            let stop = progress.part(0., 0.9).frames(length(p, a, b));
            let frames = crate::audio::render_range(p, a, b, None, true, &stop)?;
            let sample = Sample::from_frames(frames, 48000)?;
            progress.check()?;
            crate::files::atomic(&path, |file| {
                use std::io::Write;
                file.write_all(&sample.source)?;
                Ok(())
            })?;
            Ok(format!("Exported {}", path.display()))
        },
    );
}
/// Writes what is sung in these clips as timed lyrics.
pub(crate) fn lyrics(s: &Studio, ids: Vec<edit::ClipId>) {
    if ids.is_empty() {
        return;
    }
    let clips = uids(s, &ids);
    let reads = Reads::Clips(clips.clone());
    let again = again(move |s| lyrics(s, find(s, &clips)));
    start(s, "Writing lyrics", reads, again, move |p, progress| {
        let cancel = &|| progress.stopped();
        let mut tracks: Vec<_> = ids.iter().map(|id| id.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let (mut mix, a, b) = excerpt(p, &ids);
        // Words are clearest without effects or a fader pulled down.
        for &i in &tracks {
            let t = &mut mix.tracks[i];
            let mut dry = Track::new(&t.name, t.sound);
            dry.id = t.id;
            dry.clips = std::mem::take(&mut t.clips);
            for c in &mut dry.clips {
                c.muted = false;
            }
            *t = dry;
        }
        let frames = crate::audio::render_range(&mix, a, b, Some(&tracks), false, cancel)?;
        let words = crate::speech::words(&frames, 48000, cancel, &|stage| {
            use crate::speech::Stage::*;
            match stage {
                Downloading(x) => {
                    progress.stage(&format!(
                        "Downloading the speech model · {}, once",
                        crate::speech::DOWNLOAD
                    ));
                    progress.set(x.into());
                }
                Listening(x) => {
                    progress.stage("");
                    progress.set(f64::from(x) * 0.95);
                }
            }
        })?;
        edit::lyrics::heard(p, &words, f64::from(a))
    });
}
#[derive(Clone)]
pub(super) enum Tool {
    Noise,
    Clicks,
    Clip,
    Hum,
    Ess,
    Breath,
    Tune(tune::Tuning),
    Stems,
    /// Follow the recording of the clip with this ID.
    Align(u64),
    Detect,
    Peak,
    Lufs,
    Strip,
    Quantize(f32, f32),
}
pub(super) fn run(s: &Studio, ids: Vec<edit::ClipId>, tool: Tool) {
    if ids.is_empty() {
        return;
    }
    use Tool::*;
    let clips = uids(s, &ids);
    let mut read = clips.clone();
    if let Align(guide) = tool {
        read.push(guide);
    }
    // Some edits also depend on where the clips are and how loud they play.
    let reads = match tool {
        Peak | Lufs | Strip | Quantize(..) | Stems => Reads::Clips(read),
        _ => Reads::Sources(read),
    };
    let same = tool.clone();
    let again = again(move |s| run(s, find(s, &clips), same.clone()));
    start(s, "Processing audio", reads, again, move |p, progress| {
        let cancel = &|| progress.stopped();
        match tool {
            Peak | Lufs => {
                return edit::normalize(
                    p,
                    &ids,
                    if matches!(tool, Peak) { -1. } else { -14. },
                    matches!(tool, Lufs),
                );
            }
            Strip => return edit::strip_silence(p, &ids, -45., 0.18, 0.025, 0.005),
            Quantize(grid, amount) => {
                return edit::quantize_audio(p, &ids, ids[0], grid, amount, p.swing);
            }
            _ => {}
        }
        let mut reports = vec![];
        for (n, &(i, j)) in ids.iter().enumerate() {
            ensure!(!cancel(), "Cancelled");
            let part = progress.part(
                n as f64 / ids.len() as f64,
                (n + 1) as f64 / ids.len() as f64,
            );
            part.set(0.05);
            let c = p.tracks[i].clips[j].clone();
            let sample = p.samples[c.sample.context("Select only audio clips")?].clone();
            let f = &sample.frames;
            let r = sample.rate;
            let frames = match &tool {
                Noise => {
                    repair::denoise(f, r, None, 0.7, cancel).context("Noise reduction stopped")?
                }
                Clicks => repair::declick(f, r, 0.7),
                Clip => repair::declip(f),
                Hum => repair::dehum(f, r, None),
                Ess => repair::deess(f, r, 0.65),
                Breath => repair::debreath(f, r, 12.),
                Tune(t) => tune::tune(f, r, t, cancel).context("Tuning stopped")?,
                Detect => {
                    let key = analysis::key(f, r).map_or_else(|| "Unclear key".into(), |x| x.0);
                    let bpm = analysis::tempo(f, r, None)
                        .map_or_else(|| "unclear tempo".into(), |x| format!("{:.1} BPM", x.bpm));
                    reports.push(format!("{} · {key} · {bpm}", c.name));
                    continue;
                }
                Stems => {
                    let parts = separate::stems(f, r, cancel).context("Separation stopped")?;
                    let plain_clip = c.offset == 0.
                        && !c.reverse
                        && !c.repeat
                        && c.semitones == 0.
                        && c.loop_region.is_none()
                        && c.time.is_default()
                        && c.fade_in == 0.
                        && c.fade_out == 0.;
                    for (name, part) in [
                        ("Drums", parts.drums),
                        ("Bass", parts.bass),
                        ("Vocals", parts.vocals),
                        ("Other", parts.other),
                    ] {
                        ensure!(!cancel(), "Cancelled");
                        let mut t = Track::new(name, Sound::Audio);
                        if plain_clip {
                            let mut clips = edit::print::store_clips(p, name, c.start, r, part)?;
                            for out in &mut clips {
                                out.gain_db = c.gain_db;
                                out.tint = c.tint;
                            }
                            t.clips = clips.into();
                        } else {
                            let mut out = c.clone();
                            out.id = ObjectId::new();
                            out.link = None;
                            out.group = None;
                            out.name = name.into();
                            out.takes.clear();
                            out.sample = Some(crate::files::push_or_reuse(
                                p,
                                Sample::from_frames(part, r)?,
                            ));
                            t.clips.push(out);
                        }
                        p.tracks.push(t);
                    }
                    edit::mute_clips(p, &[(i, j)], false, true)?;
                    continue;
                }
                Align(guide) => {
                    let guide = p
                        .tracks
                        .iter()
                        .flat_map(|t| &t.clips)
                        .find(|c| c.id.0 == *guide)
                        .and_then(|c| c.sample)
                        .context("The guide is gone")?;
                    let guide = &p.samples[guide];
                    let map = analysis::align(f, r, &guide.frames, guide.rate, cancel);
                    ensure!(map.len() >= 2, "No matching attacks");
                    let map: Vec<_> = map
                        .into_iter()
                        .map(|(src, dst)| (dst as f64, src as f64))
                        .collect();
                    crate::dsp::stretch::render(
                        f,
                        r,
                        &map,
                        sample.seconds() as f64,
                        0.,
                        None,
                        StretchMode::Voice,
                        cancel,
                    )
                    .context("Alignment stopped")?
                }
                _ => unreachable!(),
            };
            ensure!(!cancel(), "Cancelled");
            part.set(0.8);
            let index = p.samples.len();
            p.samples.push(Sample::from_frames(frames, r)?);
            edit::replace_audio(p, &[(i, j)], index)?;
            edit::set_offset(p, &[(i, j)], false, c.offset)?;
            edit::set_loop_region(p, &[(i, j)], false, c.loop_region)?;
            edit::set_treatment(p, &[(i, j)], false, c.time)?;
        }
        Ok(if reports.is_empty() {
            format!("Processed {} recording(s)", ids.len())
        } else {
            reports.join(" · ")
        })
    });
}
