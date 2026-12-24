use super::*;
fn zone(sample: usize, root: u8) -> Zone {
    Zone {
        name: String::new(),
        sample,
        root,
        low: root,
        high: root,
        velocity_low: 0.,
        velocity_high: 1.,
        start: 0.,
        end: 0.,
        gain_db: 0.,
        pan: 0.,
        tune: 0.,
        looped: None,
    }
}
/// Map (sample, root) pairs. Repeated roots form soft-to-loud layers.
pub fn sampler(p: &mut Project, i: usize, name: &str, samples: &[(usize, u8)]) -> Result<String> {
    ensure!(
        track(p, i)?.sound != Sound::Audio && !samples.is_empty() && samples.len() <= MAX_ZONES,
        "Select a MIDI channel and 1 to 256 recordings"
    );
    let mut layers = std::collections::BTreeMap::new();
    for &(s, r) in samples {
        ensure!(
            r < 128 && s < p.samples.len(),
            "Choose sample pool entries and root notes 0 to 127"
        );
        layers.entry(r).or_insert_with(Vec::new).push(s)
    }
    let roots: Vec<_> = layers.keys().copied().collect();
    let mut inst = Sampler {
        name: name.into(),
        ..Default::default()
    };
    for (j, &r) in roots.iter().enumerate() {
        let v = &layers[&r];
        for (n, &s) in v.iter().enumerate() {
            let mut z = zone(s, r);
            z.low = if j == 0 {
                0
            } else {
                (r + roots[j - 1]) / 2 + 1
            };
            z.high = roots.get(j + 1).map_or(127, |x| (r + x) / 2);
            z.velocity_low = n as f32 / v.len() as f32;
            z.velocity_high = (n + 1) as f32 / v.len() as f32;
            if n + 1 < v.len() {
                z.velocity_high = z.velocity_high.next_down()
            }
            inst.zones.push(z);
        }
    }
    p.tracks[i].sampler = Some(Box::new(inst));
    done(p, "Built sampler", 0.)
}
/// Replace one zone, including its optional source loop.
pub fn edit_zone(p: &mut Project, i: usize, j: usize, z: Zone) -> Result<String> {
    track(p, i)?;
    let s = p
        .samples
        .get(z.sample)
        .context("Choose an existing sample")?;
    let end = if z.end == 0. { s.seconds() } else { z.end };
    ensure!(
        z.start < end
            && end <= s.seconds()
            && z.looped.is_none_or(|l| l.start >= z.start && l.end <= end),
        "Keep slice bounds inside the sample and loop inside the slice"
    );
    *p.tracks[i]
        .sampler
        .as_mut()
        .and_then(|s| s.zones.get_mut(j))
        .context("Choose an existing sampler zone")? = z;
    done(p, "Edited zone", 0.)
}
pub enum Slices<'a> {
    Grid(f32),
    Seconds(&'a [f32]),
    Transients,
}
const MAX_SLICES: usize = 128;
/// Make a chromatic one-shot instrument and replay pattern. Up to 92
/// slices start at MIDI 36. More need the keys below it.
pub fn slice_sampler(p: &mut Project, id: ClipId, cuts: Slices<'_>) -> Result<String> {
    let c = clip(p, id)?.clone();
    let mut index = sample(p, &c)?;
    let k = p.clock();
    let seconds = p.samples[index].seconds();
    ensure!(!c.repeat, "Render repeated audio before slicing");
    let start = clips::source(&k, &c, c.start);
    let end = clips::source(&k, &c, c.end()).min(seconds);
    ensure!(
        start >= 0. && start < end,
        "Choose an audible recording range"
    );
    let mut v = vec![start, end];
    match cuts {
        Slices::Seconds(s) => v.extend_from_slice(s),
        Slices::Grid(g) => {
            ensure!(
                g >= 0.001 && c.length / g <= MAX_SLICES as f32,
                "Use a grid producing 1 to 128 slices"
            );
            for n in 1..(c.length / g).ceil() as usize {
                v.push(clips::source(&k, &c, c.start + n as f32 * g))
            }
        }
        Slices::Transients => v.extend(attacks(p, id)?.iter().map(|&b| clips::source(&k, &c, b))),
    }
    v.retain(|&x| x >= start && x <= end);
    v.sort_by(f32::total_cmp);
    v.dedup_by(|x, y| (*x - *y).abs() < 0.00001);
    ensure!(
        (2..=MAX_SLICES + 1).contains(&v.len()),
        "Use 1 to 128 distinct slices"
    );
    if c.reverse {
        let s = &p.samples[index];
        let mut f = s.frames.clone();
        f.reverse();
        let rev = Sample::from_frames(f, s.rate)?;
        index = p.samples.len();
        p.samples.push(rev)
    }
    let mut t = Track::new(&c.name, Sound::Keys);
    let mut inst = Sampler {
        name: c.name.clone(),
        one_shot: true,
        attack: 0.,
        ..Default::default()
    };
    let mut pattern = Clip::new(&c.name, c.start, c.length);
    let first = 36.min(MAX_SLICES - (v.len() - 1));
    for (i, w) in v.windows(2).enumerate() {
        let pitch = (first + i) as u8;
        let mut z = zone(index, pitch);
        z.start = w[0];
        z.end = w[1];
        inst.zones.push(z);
        let a = (clips::beat(&k, &c, w[0]) - c.start).max(0.);
        let b = clips::beat(&k, &c, w[1]) - c.start;
        pattern.add(pitch, a, (b - a).max(MIN_NOTE_BEATS), 1.)
    }
    t.sampler = Some(Box::new(inst));
    t.clips.push(pattern);
    p.tracks.push(t);
    done(p, "Sliced recording", c.start)
}
