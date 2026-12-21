use super::*;
pub(super) fn tracks(p: &Project, ids: &[usize]) -> Result<Vec<usize>> {
    let v = if ids.is_empty() {
        (0..p.tracks.len()).collect()
    } else {
        ids.to_vec()
    };
    for &i in &v {
        track(p, i)?;
    }
    ensure!(
        v.iter().collect::<BTreeSet<_>>().len() == v.len(),
        "Select each track once"
    );
    Ok(v)
}
/// Remove channels and disconnect their sends and sidechains.
pub fn delete_tracks(p: &mut Project, ids: &[usize]) -> Result<String> {
    ensure!(!ids.is_empty(), "Select tracks to remove");
    let mut v = tracks(p, ids)?;
    v.sort_unstable();
    for &i in v.iter().rev() {
        p.tracks.remove(i);
    }
    p.remap(|i| v.binary_search(&i).err().map(|n| i - n));
    done(p, "Deleted tracks", 0.)
}
/// Reorder by a permutation of old indices.
pub fn reorder_tracks(p: &mut Project, order: &[usize]) -> Result<String> {
    ensure!(
        order.len() == p.tracks.len(),
        "List every track exactly once"
    );
    let v = tracks(p, order)?;
    let old = std::mem::take(&mut p.tracks);
    p.tracks = v.iter().map(|&i| old[i].clone()).collect();
    p.remap(|i| v.iter().position(|&x| x == i));
    done(p, "Reordered tracks", 0.)
}
/// Duplicate channel settings with independent clip and insert identities.
pub fn duplicate_tracks(p: &mut Project, ids: &[usize], clips: bool) -> Result<String> {
    let v = tracks(p, ids)?;
    let start = p.tracks.len();
    for &i in &v {
        let mut t = p.tracks[i].duplicate_channel();
        let targets: Vec<_> = t.automation.lanes().map(|l| l.target).collect();
        for target in targets {
            if let AutomationTarget::Plugin(id, n) = target
                && let Some(j) = p.tracks[i].inserts.iter().position(|x| x.id.0 == id.0)
            {
                t.automation.lane_mut(target).target =
                    AutomationTarget::Plugin(t.inserts[j].id.into(), n);
            }
        }
        if !clips {
            t.clips.clear();
            t.frozen = None
        }
        p.tracks.push(t)
    }
    for t in &mut p.tracks[start..] {
        let r = &mut t.routing;
        for dest in [&mut r.output, &mut r.duck, &mut r.sends[0].0] {
            if let Some(i) = dest
                && let Some(j) = v.iter().position(|x| x == i)
            {
                *i = start + j
            }
        }
        if let Some(i) = &mut r.sends[1].0
            && let Some(j) = v.iter().position(|x| x == i)
        {
            *i = start + j
        }
    }
    done(p, "Duplicated tracks", 0.)
}
/// Rename one track.
pub fn rename_track(p: &mut Project, i: usize, name: &str) -> Result<String> {
    track(p, i)?;
    p.tracks[i].name = name.into();
    done(p, "Renamed track", 0.)
}
/// Set the folder and colour of selected channels.
pub fn track_style(
    p: &mut Project,
    ids: &[usize],
    folder: &str,
    tint: Option<[u8; 3]>,
) -> Result<String> {
    for i in tracks(p, ids)? {
        p.tracks[i].folder = folder.into();
        p.tracks[i].tint = tint;
    }
    done(p, "Styled tracks", 0.)
}
/// Add, replace, move or remove a cue. Replacements keep their identity.
pub fn edit_cue(p: &mut Project, index: Option<usize>, value: Option<Cue>) -> Result<String> {
    let at = if let Some(i) = index {
        let c = p.cues.get_mut(i).context("Select an existing cue")?;
        if let Some(mut x) = value {
            x.id = c.id;
            *c = x;
            c.start
        } else {
            p.cues.remove(i).start
        }
    } else {
        let c = value.context("Supply a cue to insert")?;
        let b = c.start;
        p.cues.push(c);
        b
    };
    p.cues.sort_by(|x, y| x.start.total_cmp(&y.start));
    done(p, "Edited cues", at)
}
/// Set playback loop bounds and enablement.
pub fn set_loop(p: &mut Project, a: f32, b: f32, on: bool) -> Result<String> {
    range(a, b)?;
    ensure!(b - a >= 0.25, "Leave at least a sixteenth note in the loop");
    p.loop_start = a;
    p.loop_end = b;
    p.repeat = on;
    done(p, "Set loop", a)
}
/// Replace literal text throughout the arrangement.
pub fn replace_text(p: &mut Project, from: &str, to: &str) -> Result<String> {
    ensure!(!from.is_empty(), "Enter text to find");
    let replace = |s: &mut String| *s = s.replace(from, to);
    for t in &mut p.tracks {
        replace(&mut t.name);
        for c in &mut t.clips {
            replace(&mut c.name)
        }
    }
    for c in &mut p.cues {
        replace(&mut c.text);
        for w in &mut c.words {
            replace(&mut w.text)
        }
    }
    done(p, "Replaced text", 0.)
}
/// Replace one written MIDI pitch throughout the song.
pub fn replace_pitch(p: &mut Project, from: u8, to: u8) -> Result<String> {
    ensure!(from < 128 && to < 128, "Use MIDI pitches 0 to 127");
    for t in &mut p.tracks {
        for c in &mut t.clips {
            for n in &mut c.notes {
                if n.pitch == from {
                    n.pitch = to
                }
            }
        }
    }
    done(p, "Replaced pitches", 0.)
}
pub(super) fn store_frames(p: &mut Project, frames: Vec<[f32; 2]>) -> Result<usize> {
    ensure!(
        !frames.is_empty() && frames.iter().flatten().all(|s| s.is_finite()),
        "Supply nonempty finite stereo audio at 48 kHz"
    );
    let i = p.samples.len();
    p.samples.push(Sample::from_frames(frames, 48000)?);
    Ok(i)
}
/// Append a rendered mix or resampled track without modifying its sources.
pub fn bounce(
    p: &mut Project,
    ids: &[usize],
    name: &str,
    at: f32,
    frames: Vec<[f32; 2]>,
) -> Result<String> {
    tracks(p, ids)?;
    let index = store_frames(p, frames)?;
    let k = p.clock();
    let end = k.beat(k.seconds(at.into()) + p.samples[index].seconds() as f64) as f32;
    let mut t = Track::new(name, Sound::Audio);
    let mut c = Clip::new(name, at, end - at);
    c.sample = Some(index);
    t.clips.push(c);
    p.tracks.push(t);
    done(p, "Bounced audio", at)
}
/// Print one track's render to a fresh audio channel.
pub fn resample(p: &mut Project, i: usize, at: f32, frames: Vec<[f32; 2]>) -> Result<String> {
    let name = track(p, i)?.name.clone();
    bounce(p, &[i], &name, at, frames)
}
/// Consolidate a selection, printing MIDI onto a separate audio channel.
pub fn consolidate(p: &mut Project, ids: &[ClipId], frames: Vec<[f32; 2]>) -> Result<String> {
    let set = selection(p, ids, false)?;
    let i = ids[0].0;
    ensure!(
        set.iter().all(|x| x.0 == i),
        "Select one channel to consolidate"
    );
    if p.tracks[i].sound == Sound::Audio {
        return glue(p, ids, Some(frames));
    }
    let at = set
        .iter()
        .map(|&(_, j)| p.tracks[i].clips[j].start)
        .fold(MAX_BEATS, f32::min);
    resample(p, i, at, frames)?;
    remove(p, set);
    done(p, "Consolidated MIDI", at)
}
/// Substitute rendered playback while retaining editable sources.
pub fn freeze(p: &mut Project, i: usize, frames: Vec<[f32; 2]>) -> Result<String> {
    track(p, i)?;
    let sample = store_frames(p, frames)?;
    p.tracks[i].frozen = Some(Frozen { sample });
    done(p, "Froze track", 0.)
}
/// Resume live playback from the retained sources.
pub fn unfreeze(p: &mut Project, i: usize) -> Result<String> {
    track(p, i)?;
    p.tracks[i].frozen = None;
    done(p, "Unfroze track", 0.)
}
