//! A step sequencer over every instrument at once. Steps are ordinary notes in
//! ordinary clips, so the piano roll and the arrangement show the same music.
use super::*;

/// One line of the rack: a drum of a kit, or one pitch of an instrument.
#[derive(Clone, Debug, PartialEq)]
pub struct RackRow {
    pub track: usize,
    pub pitch: u8,
    pub name: String,
}

/// Lines for every track that plays notes. A kit gets a line for each drum it
/// uses. An instrument gets its most played pitch, unless `chosen` names one.
pub fn rack_rows(p: &Project, chosen: impl Fn(u64) -> Option<u8>) -> Vec<RackRow> {
    let mut rows = vec![];
    for (track, t) in p.tracks.iter().enumerate() {
        if t.bus || t.sound == Sound::Audio {
            continue;
        }
        let mut uses = [0_u32; 128];
        for n in t.clips.iter().flat_map(|c| &c.notes) {
            uses[usize::from(n.pitch)] += 1;
        }
        if t.sound != Sound::Drums {
            let common = (0..128_u8)
                .filter(|&n| uses[usize::from(n)] > 0)
                .max_by_key(|&n| uses[usize::from(n)]);
            let pitch = chosen(t.id.0).or(common).unwrap_or(60);
            rows.push(RackRow {
                track,
                pitch,
                name: pitch_name_in(pitch, p.key_at(0.)),
            });
            continue;
        }
        if uses.iter().all(|&n| n == 0) {
            for pitch in [36, 38, 42] {
                uses[pitch] = 1;
            }
        }
        // The usual drums first, in the order the step grid shows them.
        let mut kit = Clip::new("", 0., 1.);
        for (pitch, _) in uses.iter().enumerate().filter(|(_, n)| **n > 0) {
            kit.add(pitch as u8, 0., 0.1, 1.);
        }
        for (pitch, name) in drum_rows(&kit) {
            if uses[usize::from(pitch)] > 0 {
                rows.push(RackRow { track, pitch, name });
            }
        }
    }
    rows
}

/// The clip that holds a step, and where the step starts inside it.
pub(super) fn holder(t: &Track, beat: f32) -> Option<(usize, f32)> {
    let i = t
        .clips
        .iter()
        .position(|c| beat >= c.start - 1e-4 && beat < c.end() - 1e-4)?;
    Some((i, (beat - t.clips[i].start).max(0.)))
}

/// The loudest note of a pitch that starts within a step.
pub fn rack_step(t: &Track, pitch: u8, beat: f32, step: f32) -> Option<f32> {
    let (i, at) = holder(t, beat)?;
    let hits = t.clips[i]
        .notes
        .iter()
        .filter(|n| n.pitch == pitch && n.start >= at - 1e-3 && n.start < at + step - 1e-3);
    hits.map(|n| n.velocity).max_by(f32::total_cmp)
}

/// Set or clear one step. A bar without a clip gets one. Returns the clip it
/// landed in, or None when there was nothing to clear.
pub fn set_rack_step(
    p: &mut Project,
    (i, pitch): (usize, u8),
    beat: f32,
    step: f32,
    velocity: Option<f32>,
) -> Result<Option<usize>> {
    ensure!(
        pitch < 128 && (0. ..MAX_BEATS).contains(&beat) && step >= MIN_NOTE_BEATS,
        "Choose a step inside the song"
    );
    let bar = p.meter.bar_at(beat);
    let (from, to) = (p.meter.bar_start(bar), p.meter.bar_end(bar).min(MAX_BEATS));
    track(p, i)?;
    let t = &mut p.tracks[i];
    ensure!(
        !t.bus && t.sound != Sound::Audio,
        "Steps need an instrument or drum track"
    );
    let (j, at) = match (holder(t, beat), velocity) {
        (Some(found), _) => found,
        (None, None) => return Ok(None),
        (None, Some(_)) => {
            // Take the free part of the bar between its neighbors.
            let start = t
                .clips
                .iter()
                .map(Clip::end)
                .filter(|&end| end <= beat + 1e-4)
                .fold(from, f32::max);
            let end = t
                .clips
                .iter()
                .map(|c| c.start)
                .filter(|&start| start > beat)
                .fold(to, f32::min);
            t.clips.push(Clip::new("Pattern", start, end - start));
            (t.clips.len() - 1, (beat - start).max(0.))
        }
    };
    let c = &mut t.clips[j];
    let here = |n: &Note| n.pitch == pitch && n.start >= at - 1e-3 && n.start < at + step - 1e-3;
    match velocity {
        None => {
            if !c.notes.iter().any(here) {
                return Ok(None);
            }
            c.notes.retain(|n| !here(n));
        }
        Some(velocity) => {
            let velocity = velocity.clamp(0., 1.);
            if c.notes.iter().any(here) {
                for n in c.notes.iter_mut().filter(|n| here(n)) {
                    n.velocity = velocity;
                }
            } else {
                let length = step.min(c.length - at).max(MIN_NOTE_BEATS);
                c.add(pitch, at, length, velocity);
            }
        }
    }
    Ok(Some(j))
}

/// Clear a line between two beats, then place a hit every `every` steps.
/// Zero only clears.
pub fn fill_rack_row(
    p: &mut Project,
    row: (usize, u8),
    range: std::ops::Range<f32>,
    step: f32,
    every: usize,
    velocity: f32,
) -> Result<String> {
    ensure!(step >= 1. / 64., "Choose a longer step");
    let steps = ((range.end - range.start) / step - 1e-3).ceil().max(0.) as usize;
    for k in 0..steps {
        let beat = range.start + k as f32 * step;
        let hit = every > 0 && k % every == 0;
        set_rack_step(p, row, beat, step, None)?;
        if hit {
            set_rack_step(p, row, beat, step, Some(velocity))?;
        }
    }
    Ok(if every == 0 {
        "Cleared the row".into()
    } else {
        format!("Filled every {every} steps")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_notes_in_clips_across_tracks() {
        let mut p = Project::default();
        p.tracks.push(Track::new("Kit", Sound::Drums));
        p.tracks.push(Track::new("Bass", Sound::Bass));
        p.tracks.push(Track::new("Voice", Sound::Audio));
        let names = |p: &Project| -> Vec<_> {
            rack_rows(p, |_| None)
                .into_iter()
                .map(|r| (r.track, r.name))
                .collect()
        };
        assert_eq!(
            names(&p),
            [
                (0, "Kick".into()),
                (0, "Snare".into()),
                (0, "Hat".into()),
                (1, "C4".into())
            ]
        );
        assert_eq!(
            set_rack_step(&mut p, (0, 36), 5., 0.25, None).unwrap(),
            None
        );
        assert!(p.tracks[0].clips.is_empty(), "clearing makes no clip");
        set_rack_step(&mut p, (0, 36), 5., 0.25, Some(0.8)).unwrap();
        let c = &p.tracks[0].clips[0];
        assert_eq!((c.start, c.length, c.notes[0].start), (4., 4., 1.));
        assert_eq!(rack_step(&p.tracks[0], 36, 5., 0.25), Some(0.8));
        assert_eq!(rack_step(&p.tracks[0], 36, 5.25, 0.25), None);
        assert_eq!(rack_step(&p.tracks[0], 38, 5., 0.25), None);
        set_rack_step(&mut p, (0, 36), 5., 0.25, Some(0.3)).unwrap();
        assert_eq!(p.tracks[0].clips[0].notes.len(), 1, "a step holds one hit");
        set_rack_step(&mut p, (0, 36), 5., 0.25, None).unwrap();
        assert!(p.tracks[0].clips[0].notes.is_empty());
        assert!(set_rack_step(&mut p, (2, 36), 5., 0.25, Some(1.)).is_err());
        p.validate().unwrap();
    }

    #[test]
    fn a_new_clip_fits_between_its_neighbors() {
        let mut p = Project::default();
        let mut t = Track::new("Bass", Sound::Bass);
        t.clips.push(Clip::new("a", 0., 1.));
        t.clips.push(Clip::new("b", 3., 3.));
        p.tracks.push(t);
        let row = (0, 40);
        assert_eq!(
            set_rack_step(&mut p, row, 2., 0.25, Some(1.)).unwrap(),
            Some(2)
        );
        let c = &p.tracks[0].clips[2];
        assert_eq!((c.start, c.end(), c.notes[0].start), (1., 3., 1.));
        fill_rack_row(&mut p, row, 0.0..8., 0.25, 4, 0.7).unwrap();
        p.validate().unwrap();
        let hits: Vec<_> = (0..32)
            .filter(|&k| rack_step(&p.tracks[0], 40, k as f32 * 0.25, 0.25).is_some())
            .collect();
        assert_eq!(hits, [0, 4, 8, 12, 16, 20, 24, 28]);
        fill_rack_row(&mut p, row, 0.0..8., 0.25, 0, 0.7).unwrap();
        assert!(p.tracks[0].clips.iter().all(|c| c.notes.is_empty()));
    }
}
