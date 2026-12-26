use super::*;
/// Report editing and playback hazards without changing the project.
pub fn problems(p: &Project) -> Vec<String> {
    let k = p.clock();
    let mut out = vec![];
    for (i, t) in p.tracks.iter().enumerate() {
        let label = format!("Track {} ({})", i + 1, t.name);
        if t.disabled {
            out.push(format!("{label} is disabled"))
        }
        if t.mute || t.volume_db <= -60. || (!t.solo && p.tracks.iter().any(|x| x.solo)) {
            out.push(format!("{label} is silent in the mix"))
        }
        let mut audible = t.bus || t.frozen.is_some();
        let mut end = 0.;
        // One line for each kind of slip, however often it happens.
        let (mut overlaps, mut strays) = (vec![], vec![]);
        let mut sorted: Vec<_> = t.clips.iter().collect();
        sorted.sort_by(|x, y| x.start.total_cmp(&y.start));
        for c in sorted {
            let name = format!("{label}, {} at bar {}", c.name, p.meter.bar_at(c.start));
            if !c.muted && c.start < end - 0.005 {
                overlaps.push(c.start)
            }
            if !c.muted {
                end = end.max(c.end());
            }
            if let Some(i) = c.sample {
                let duration = k.span(c.start.into(), c.end().into()) as f32;
                if c.fade_in + c.fade_out > duration {
                    out.push(format!("{name} has clipped fades"))
                }
                let Some(s) = p.samples.get(i) else {
                    out.push(format!("{name} is missing its recording"));
                    continue;
                };
                let start = clips::source(&k, c, c.start);
                let finish = clips::source(&k, c, c.end());
                if !c.repeat && finish > s.seconds() + 0.001 {
                    let available = (k.span(c.start.into(), clips::beat(&k, c, s.seconds()).into())
                        as f32)
                        .max(0.);
                    out.push(format!("{name} extends past the audio end ({available:.2} s recording in a {duration:.2} s passage)"));
                    if duration - available > 0.05 * duration {
                        out.push(format!(
                            "{name} may have a tempo mismatch across {:.2} bars",
                            p.meter.bars_between(c.start, c.end())
                        ))
                    }
                }
                if !c.muted
                    && c.gain_db > -60.
                    && start < s.seconds()
                    && s.frames.iter().any(|f| *f != [0.; 2])
                {
                    audible = true
                }
            } else {
                for n in &c.notes {
                    if !c.muted
                        && n.velocity > 0.
                        && n.expression.articulation != Articulation::Mute
                    {
                        audible = true
                    }
                    let key = p.key_at(c.start + n.start);
                    if t.sound != Sound::Drums
                        && tools::scale(key).is_some_and(|mask| !mask[n.pitch as usize % 12])
                    {
                        strays.push((pitch_name_in(n.pitch, key), key, c.start))
                    }
                }
            }
        }
        if let Some(first) = overlaps.first() {
            let (n, bar) = (overlaps.len(), p.meter.bar_at(*first));
            out.push(format!(
                "{label} overlapping clips: {n}, first at bar {bar}"
            ))
        }
        if let Some((_, key, first)) = strays.first() {
            let mut names: Vec<_> = strays.iter().map(|(name, ..)| name.clone()).collect();
            names.sort_unstable();
            names.dedup();
            out.push(format!(
                "{label} notes outside {key}: {} ({}), first at bar {}",
                strays.len(),
                names.join(" "),
                p.meter.bar_at(*first)
            ))
        }
        if !audible {
            out.push(format!("{label} has nothing audible"))
        }
    }
    out
}
