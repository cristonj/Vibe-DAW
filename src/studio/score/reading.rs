//! Connect is another front end for the score controls. Never change the
//! project, and use the same choices as the native sidebar.
use super::*;
use anyhow::{Context, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Reading {
    first: Option<u32>,
    last: Option<u32>,
    grid: Option<i32>,
    thirds: Option<bool>,
    concert: Option<bool>,
    names: Option<bool>,
    fingers: Option<bool>,
    markers: Option<bool>,
    muted: Option<bool>,
    parts: Vec<Override>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Override {
    index: usize,
    instrument: Option<String>,
    clef: Option<String>,
    shift: Option<i32>,
    view: Option<String>,
    tuning: Option<String>,
}

impl Score {
    pub(in crate::studio) fn apply_reading(&mut self, value: &Value) -> anyhow::Result<()> {
        let r: Reading = serde_json::from_value(value.clone())?;
        let first = r.first.unwrap_or(self.first);
        let last = r.last.unwrap_or(self.last);
        ensure!(
            self.first <= first && first <= last && last <= self.last,
            "Choose bars within this song."
        );
        (self.first, self.last) = (first, last);
        if let Some(grid) = r.grid {
            self.grid = GRIDS
                .into_iter()
                .find(|i| 96 / i == grid)
                .context("Unknown note grid")?;
        }
        self.thirds = r.thirds.unwrap_or(self.thirds);
        self.concert = r.concert.unwrap_or(self.concert);
        self.names = r.names.unwrap_or(self.names);
        self.fingers = r.fingers.unwrap_or(self.fingers);
        self.markers = r.markers.unwrap_or(self.markers);
        self.muted = r.muted.unwrap_or(self.muted);
        ensure!(r.parts.len() <= self.parts.len(), "Too many parts");
        for change in r.parts {
            let part = self.parts.get_mut(change.index).context("Unknown part")?;
            if let Some(instrument) = change.instrument {
                let &(name, clef, shift) = PARTS
                    .iter()
                    .find(|p| p.0 == instrument)
                    .context("Unknown instrument")?;
                part.set_instrument(name, clef, shift);
            }
            if let Some(clef) = change.clef {
                part.clef = CLEFS
                    .into_iter()
                    .find(|c| c.info().0 == clef)
                    .context("Unknown clef")?;
                part.auto = false;
            }
            if let Some(shift) = change.shift {
                ensure!((-36..=36).contains(&shift), "Invalid written pitch");
                part.shift = shift;
            }
            if let Some(view) = change.view {
                part.view = View::ALL
                    .into_iter()
                    .find(|v| v.name() == view)
                    .context("Unknown staff view")?;
            }
            if let Some(tuning) = change.tuning {
                part.tuning = Some(
                    hands::tunings(&part.instrument)
                        .iter()
                        .position(|t| t.name == tuning)
                        .context("Unknown tuning")?,
                );
            }
        }
        Ok(())
    }

    pub(in crate::studio) fn reading(&self, p: &Project, tracks: &[usize]) -> Value {
        let clock = p.clock();
        let parts = tracks
            .iter()
            .map(|&index| {
                let part = &self.parts[index];
                json!({"index":index,"instrument":part.instrument,"clef":part.clef.info().0,
                "shift":part.shift,"view":part.view.name(),
                "tuning":part.tuning.map(|i|hands::tunings(&part.instrument)[i].name)})
            })
            .collect::<Vec<_>>();
        let instruments = PARTS
            .iter()
            .map(|&(name, clef, shift)| {
                json!({"name":name,"clef":clef.info().0,"shift":shift,
            "tunings":hands::tunings(name).iter().map(|t|t.name).collect::<Vec<_>>()})
            })
            .collect::<Vec<_>>();
        let starts = (self.first..=self.last)
            .map(|i| clock.seconds(p.meter.bar_start(i).into()))
            .collect::<Vec<_>>();
        json!({"first":self.first,"last":self.last,"end":p.meter.bar_before(p.beats()),"starts":starts,
            "grid":96/self.grid,"grids":GRIDS.map(|i|96/i),"thirds":self.thirds,"concert":self.concert,
            "names":self.names,"fingers":self.fingers,"markers":self.markers,"muted":self.muted,
            "parts":parts,"clefs":CLEFS.map(|c|c.info().0),"instruments":instruments,"views":View::ALL.map(|v|v.name())})
    }
}

/// Compact score for Producer. Use the same quantization, transposition,
/// spelling and recording transcription as the desktop page.
pub(crate) fn inspect_score(
    p: &Project,
    tracks: &[usize],
    first: u32,
    last: Option<u32>,
    concert: Option<bool>,
) -> anyhow::Result<Value> {
    let mut score = Score::new(p);
    score.sync(p);
    ensure!(
        (1..=8).contains(&tracks.len())
            && tracks
                .iter()
                .all(|&i| p.tracks.get(i).is_some_and(|t| readable(p, t))),
        "Choose 1-8 readable tracks"
    );
    let last = last.unwrap_or_else(|| first.saturating_add(7).min(score.last));
    ensure!(
        first >= 1 && last >= first && last <= score.last && last - first < 32,
        "Choose up to 32 consecutive bars within the song"
    );
    score.first = first;
    score.last = last;
    score.concert = concert.unwrap_or(true);
    ensure!(score.only(p, tracks), "No clear notes in these parts");
    let mut parts = vec![];
    for &index in tracks {
        let part = &score.parts[index];
        let track = part.heard.as_ref().map_or(&p.tracks[index], |h| &h.track);
        let bars = measures(p, track, part.clef == Clef::Percussion, first, last, &score);
        let mut events = vec![];
        for (i, bar) in bars.iter().enumerate() {
            let number = first + i as u32;
            let key = fifths(
                p.key_at(p.meter.bar_start(number)),
                part.shift(score.concert),
            );
            for slice in bar {
                for n in &slice.notes {
                    if n.start != slice.at && !(i == 0 && slice.at == 0 && n.start < 0) {
                        continue;
                    }
                    let label = Pitch::new(n.midi, part, score.concert, key).label(part.octaves());
                    events.push(json!([number, slice.at, n.end - slice.at, n.midi, label]));
                    ensure!(events.len() <= 4096, "Too many notes, choose fewer bars");
                }
            }
        }
        parts.push(json!({"track":index,"instrument":part.instrument,"clef":part.clef.info().0,"events":events}));
    }
    let chords = score.phone_chords(p)?;
    Ok(
        json!({"first":first,"last":last,"ticks_per_beat":DIV,"columns":["bar","tick","duration_ticks","sounding_midi","written_pitch"],"parts":parts,"chords":chords}),
    )
}
