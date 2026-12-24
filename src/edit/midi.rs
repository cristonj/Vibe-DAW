use super::*;
pub(super) fn snap(b: f32, g: f32, s: f32) -> f32 {
    let i = (b / g).round();
    (i + if i % 2. != 0. { s * 0.5 } else { 0. }) * g
}
fn notes(
    p: &mut Project,
    ids: &[ClipId],
    label: &str,
    mut f: impl FnMut(&mut Clip) -> Result<()>,
) -> Result<String> {
    change(p, ids, false, label, |c| {
        ensure!(c.sample.is_none(), "Select MIDI clips");
        f(c)
    })
}
/// Run a piano-roll transformation on all selected notes.
pub fn piano_edit(p: &mut Project, ids: &[ClipId], edit: tools::Edit) -> Result<String> {
    let meter = p.meter.clone();
    notes(p, ids, "Edited MIDI", |c| {
        c.notes = tools::apply(c, &(0..c.notes.len()).collect::<Vec<_>>(), &meter, edit)
            .map_err(anyhow::Error::msg)?
            .into();
        Ok(())
    })
}
/// Quantize attacks and optionally releases, with delayed offbeats.
pub fn quantize(
    p: &mut Project,
    ids: &[ClipId],
    grid: f32,
    strength: f32,
    ends: bool,
    swing: f32,
) -> Result<String> {
    unit(strength)?;
    unit(swing)?;
    ensure!(
        grid >= 0.001 && grid.is_finite(),
        "Use a grid of at least 0.001 beats"
    );
    let m = p.meter.clone();
    notes(p, ids, "Quantized notes", |c| {
        let q = |b: f32| {
            let a = m.bar_start(m.bar_at(b + c.start)) - c.start;
            b + (snap(b - a, grid, swing) + a - b) * strength
        };
        for n in &mut c.notes {
            let end = n.start + n.duration;
            n.start = q(n.start).clamp(0., c.length.next_down());
            if ends {
                n.duration = (q(end) - n.start).max(MIN_NOTE_BEATS)
            }
        }
        Ok(())
    })
}
/// Move offbeats toward the swung grid.
pub fn swing(p: &mut Project, ids: &[ClipId], grid: f32, amount: f32) -> Result<String> {
    quantize(p, ids, grid, 1., false, amount)
}
/// Use repeatable timing and velocity jitter.
pub fn humanize(
    p: &mut Project,
    ids: &[ClipId],
    beats: f32,
    velocity: f32,
    seed: u32,
) -> Result<String> {
    unit(velocity)?;
    ensure!(
        beats >= 0. && beats.is_finite(),
        "Use nonnegative timing jitter"
    );
    piano_edit(
        p,
        ids,
        tools::Edit::Humanize {
            beats,
            velocity,
            seed,
        },
    )
}
/// Reflect note starts and ends in time.
pub fn reverse_notes(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    piano_edit(p, ids, tools::Edit::Reverse)
}
/// Reflect pitches around the selected pitch centre.
pub fn invert(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    piano_edit(p, ids, tools::Edit::Invert)
}
/// Transpose by semitones or steps in the key at each attack.
pub fn transpose(p: &mut Project, ids: &[ClipId], amount: i16, degrees: bool) -> Result<String> {
    ensure!(
        (-127..=127).contains(&amount),
        "Transpose by at most 127 steps"
    );
    let project = p.clone();
    notes(p, ids, "Transposed notes", |c| {
        for n in &mut c.notes {
            let mut pitch = n.pitch as i16;
            if degrees {
                let key = tools::scale(project.key_at(c.start + n.start))
                    .context("Set a song key first")?;
                for _ in 0..amount.unsigned_abs() {
                    loop {
                        pitch += amount.signum();
                        if key[pitch.rem_euclid(12) as usize] {
                            break;
                        }
                    }
                }
            } else {
                pitch += amount
            }
            ensure!(
                (0..128).contains(&pitch),
                "Reduce transposition to keep pitches in 0 to 127"
            );
            n.pitch = pitch as u8;
        }
        Ok(())
    })
}
pub enum Velocity {
    Scale(f32),
    Offset(f32),
    Ramp(f32, f32),
    Compress { threshold: f32, ratio: f32 },
}
/// Modify normalized velocity. Ramps span the first to last attack.
pub fn velocity(p: &mut Project, ids: &[ClipId], edit: Velocity) -> Result<String> {
    notes(p, ids, "Adjusted velocity", |c| {
        let a = c.notes.iter().map(|n| n.start).fold(c.length, f32::min);
        let b = c.notes.iter().map(|n| n.start).fold(0., f32::max);
        for n in &mut c.notes {
            let v = n.velocity;
            n.velocity = match edit {
                Velocity::Scale(x) => v * x,
                Velocity::Offset(x) => v + x,
                Velocity::Ramp(l, r) => l + (r - l) * (n.start - a) / (b - a).max(MIN_NOTE_BEATS),
                Velocity::Compress { threshold, ratio } => {
                    unit(threshold)?;
                    ensure!(ratio >= 1., "Use a compression ratio of at least 1");
                    v.min(threshold) + (v - threshold).max(0.) / ratio
                }
            }
            .clamp(0., 1.)
        }
        Ok(())
    })
}
pub enum Length {
    Scale(f32),
    Fixed(f32),
    Legato,
    Staccato,
}
/// Articulate chords together, stopping legato at the next distinct onset.
pub fn note_length(p: &mut Project, ids: &[ClipId], edit: Length) -> Result<String> {
    notes(p, ids, "Changed note lengths", |c| {
        let mut onsets: Vec<_> = c.notes.iter().map(|n| n.start).collect();
        onsets.sort_by(f32::total_cmp);
        for n in &mut c.notes {
            n.duration = match edit {
                Length::Scale(x) => n.duration * x,
                Length::Fixed(x) => x,
                Length::Staccato => n.duration * 0.5,
                Length::Legato => {
                    onsets
                        .get(onsets.partition_point(|&x| x <= n.start))
                        .copied()
                        .unwrap_or(c.length)
                        - n.start
                }
            };
            ensure!(
                n.duration >= MIN_NOTE_BEATS,
                "Leave at least 0.001 beats per note"
            );
        }
        Ok(())
    })
}
/// Capture local onset offsets and relative dynamics from audio or MIDI.
pub fn extract_groove(p: &mut Project, id: ClipId, name: &str, grid: f32) -> Result<String> {
    let c = clip(p, id)?;
    ensure!(
        (0.03125..=4.).contains(&grid),
        "Use a groove grid from 1/32 to 4 beats"
    );
    let hits: Vec<_> = if c.sample.is_some() {
        attacks(p, id)?
            .into_iter()
            .map(|b| (b - c.start, 1.))
            .collect()
    } else {
        c.notes.iter().map(|n| (n.start, n.velocity)).collect()
    };
    ensure!(!hits.is_empty(), "Choose a clip with detectable attacks");
    let avg = (hits.iter().map(|x| x.1).sum::<f32>() / hits.len() as f32).max(0.001);
    let mut steps = vec![(0., 1.); ((c.length / grid).ceil() as usize).clamp(1, 256)];
    for (b, v) in hits {
        let i = (b / grid).round() as usize;
        if let Some(step) = steps.get_mut(i) {
            *step = ((b - i as f32 * grid).clamp(-1., 1.), (v / avg).min(4.));
        }
    }
    let at = c.start;
    p.grooves.retain(|g| g.name != name);
    p.grooves.push(Groove {
        name: name.into(),
        grid,
        steps,
    });
    done(p, "Captured groove", at)
}
/// Blend MIDI timing and velocity toward a named repeating groove.
pub fn apply_groove(p: &mut Project, ids: &[ClipId], name: &str, strength: f32) -> Result<String> {
    unit(strength)?;
    let g = p
        .grooves
        .iter()
        .find(|g| g.name == name)
        .context("Choose a saved groove")?
        .clone();
    notes(p, ids, "Applied groove", |c| {
        for n in &mut c.notes {
            let i = (n.start / g.grid).round();
            let (d, v) = g.steps[i as usize % g.steps.len()];
            n.start =
                (n.start + strength * (i * g.grid + d - n.start)).clamp(0., c.length.next_down());
            n.velocity = (n.velocity * (1. + strength * (v - 1.))).clamp(0., 1.);
        }
        Ok(())
    })
}
/// Replace one controller in a half-open local range. Empty data clears it.
pub fn controls(
    p: &mut Project,
    ids: &[ClipId],
    control: Control,
    a: f32,
    b: f32,
    data: &[ControlPoint],
) -> Result<String> {
    range(a, b)?;
    ensure!(
        data.iter().all(|x| x.control == control
            && (a..b).contains(&x.beat)
            && control.range().contains(&x.value)),
        "Use the selected control, valid values and beats inside the replacement range"
    );
    notes(p, ids, "Edited controls", |c| {
        c.controls
            .retain(|x| x.control != control || !(a..b).contains(&x.beat));
        c.controls.extend_from_slice(data);
        c.controls.sort_by(|x, y| x.beat.total_cmp(&y.beat));
        Ok(())
    })
}
/// Set per-note curves and articulation by note index.
pub fn expression(
    p: &mut Project,
    id: ClipId,
    indices: &[usize],
    value: Expression,
) -> Result<String> {
    notes(p, &[id], "Edited expression", |c| {
        for &i in indices {
            c.notes
                .get_mut(i)
                .context("Choose an existing note")?
                .expression = value;
        }
        Ok(())
    })
}
/// Map articulations to MIDI switches.
pub fn keyswitches(p: &mut Project, i: usize, keys: Vec<Keyswitch>) -> Result<String> {
    ensure!(track(p, i)?.sound != Sound::Audio, "Choose a MIDI track");
    p.tracks[i].keyswitches = keys;
    done(p, "Set keyswitches", 0.)
}
/// Sets how a built-in instrument plays. None is the voice as it is.
pub fn tone(p: &mut Project, i: usize, tone: Option<Tone>) -> Result<String> {
    let t = track(p, i)?;
    let plain = Tone::of(t.sound);
    ensure!(
        plain.is_some() && t.sampler.is_none(),
        "{} has no sound controls. Choose keys, bass, pad, pluck, lead or bell",
        t.name
    );
    p.tracks[i].tone = tone.filter(|_| tone != plain);
    done(p, "Changed the sound", 0.)
}
/// Switch from a sampler or synth to another built-in instrument.
pub fn sound(p: &mut Project, i: usize, sound: Sound) -> Result<String> {
    ensure!(
        track(p, i)?.sound != Sound::Audio && sound != Sound::Audio,
        "Choose a MIDI track and instrument"
    );
    p.tracks[i].play(sound);
    done(p, "Changed instrument", 0.)
}
