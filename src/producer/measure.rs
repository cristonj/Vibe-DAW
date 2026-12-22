//! Renders and measures passages for Producer. Every tool call holds up the agent, so
//! passages render side by side and each one is measured only once per draft.
use super::*;
use crate::{
    dsp::analysis::{self, Levels},
    parallel,
};
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

pub(super) const RATE: u32 = crate::audio::EXPORT_RATE;
/// The longest passage one question can cover.
const MAX_SECONDS: f64 = 90.;
/// Long enough to judge a passage and short enough to keep edits flowing.
const CHECK_SECONDS: f64 = 30.;

pub(super) type Cancel<'a> = &'a (dyn Fn() -> bool + Sync);

/// A stretch of the song as sent, or of the draft, alone or as the whole mix.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Passage {
    pub original: bool,
    pub from: f32,
    pub to: f32,
    pub track: Option<usize>,
}
type Key = (bool, u32, u32, Option<usize>);
impl Passage {
    fn key(&self) -> Key {
        (
            self.original,
            self.from.to_bits(),
            self.to.to_bits(),
            self.track,
        )
    }
}

#[derive(Clone)]
pub(super) struct Measured {
    pub levels: Levels,
    pub bands: [f32; 10],
}

pub(super) fn render(
    p: &Project,
    from: f32,
    to: f32,
    solo: &[usize],
    cancel: Cancel,
) -> Result<Vec<[f32; 2]>> {
    let solo = (!solo.is_empty()).then_some(solo);
    crate::audio::render_range(p, from, to, solo, true, cancel)
}
/// The end of a passage, no later than `to`, that stays quick to render.
pub(super) fn within(p: &Project, from: f32, to: f32) -> f32 {
    let clock = p.clock();
    to.min(clock.beat(clock.seconds(from.into()) + MAX_SECONDS) as f32)
}

/// What is already known about the song as sent and the current draft.
#[derive(Default)]
pub(super) struct Cache(Mutex<HashMap<Key, Measured>>);
impl Cache {
    fn get(&self, passage: &Passage) -> Option<Measured> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.get(&passage.key()).cloned()
    }
    /// Measures `passages` of `draft` or `old`, rendering whatever is new side by side.
    pub fn measure(
        &self,
        draft: &Project,
        old: &Project,
        passages: &[Passage],
        cancel: Cancel,
    ) -> Result<Vec<Measured>> {
        let mut missing: Vec<Passage> = vec![];
        for passage in passages {
            if self.get(passage).is_none() && !missing.contains(passage) {
                missing.push(*passage)
            }
        }
        let fresh = parallel::passages(missing.iter().collect(), |x: &Passage| {
            ensure!(!cancel(), "Cancelled");
            let song = if x.original { old } else { draft };
            let frames = render(song, x.from, x.to, x.track.as_slice(), cancel)?;
            Ok(Measured {
                levels: analysis::levels(&frames, RATE),
                bands: analysis::spectrum(&frames, RATE),
            })
        });
        for (passage, measured) in missing.iter().zip(fresh) {
            let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            known.insert(passage.key(), measured?);
        }
        passages
            .iter()
            .map(|x| self.get(x).context("A passage was not measured"))
            .collect()
    }
    /// Forgets the draft after an edit. The song as sent never changes.
    pub fn changed(&self) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|key, _| key.0)
    }
    /// Compares a changed passage before and after. True means something needs attention.
    pub fn check(
        &self,
        draft: &Project,
        old: &Project,
        (from, to): (f32, f32),
        cancel: Cancel,
    ) -> Result<(String, bool)> {
        let clock = draft.clock();
        let longest = clock.beat(clock.seconds(from.into()) + CHECK_SECONDS) as f32;
        let to = to.min(longest).min(draft.beats().max(old.beats()));
        let passage = |original| Passage {
            original,
            from,
            to,
            track: None,
        };
        let both = self.measure(draft, old, &[passage(true), passage(false)], cancel)?;
        let (a, b) = (&both[0].levels, &both[1].levels);
        let prior = slips(old);
        let issues: Vec<_> = slips(draft)
            .into_iter()
            .filter(|x| !prior.contains(x))
            .collect();
        let silent = a.peak_dbfs.is_some() && b.peak_dbfs.is_none();
        let clips = b.clipped > 0 || b.true_peak_dbfs.is_some_and(|x| x > 0.);
        let db = |v: Option<f32>| v.map_or("n/a".into(), |x| format!("{x:.1}"));
        Ok((
            format!(
                "Checked: beats {from:.1}–{to:.1}, peak {} → {} dBFS, {} → {} LUFS, {} clipped samples{}{}{}",
                db(a.peak_dbfs),
                db(b.peak_dbfs),
                db(a.lufs),
                db(b.lufs),
                b.clipped,
                if clips { " (overload)" } else { "" },
                if silent { ", went silent" } else { "" },
                issues.first().map_or(String::new(), |s| format!(", {s}"))
            ),
            silent || clips || !issues.is_empty(),
        ))
    }
}
/// Slips worth raising on their own. Muting, empty tracks and chromatic notes
/// are musical choices, so those only appear when asked for.
fn slips(p: &Project) -> Vec<String> {
    crate::edit::problems(p)
        .into_iter()
        .filter(|s| {
            ["overlaps", "past the audio", "missing its", "clipped fades"]
                .iter()
                .any(|k| s.contains(k))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    #[test]
    fn a_passage_is_measured_once_until_the_draft_changes() -> Result<()> {
        let p = Project::demo();
        let cache = Cache::default();
        let calls = AtomicUsize::new(0);
        let cancel = || {
            calls.fetch_add(1, Relaxed);
            false
        };
        let passage = |original| Passage {
            original,
            from: 0.,
            to: 1.,
            track: None,
        };
        let both = [passage(true), passage(false)];
        let first = cache.measure(&p, &p, &both, &cancel)?;
        assert_eq!(first[0].levels.peak_dbfs, first[1].levels.peak_dbfs);
        let rendered = calls.load(Relaxed);
        cache.measure(&p, &p, &both, &cancel)?;
        assert_eq!(calls.load(Relaxed), rendered);
        cache.changed();
        cache.measure(&p, &p, &both, &cancel)?;
        assert!((rendered + 1..rendered * 2).contains(&calls.load(Relaxed)));
        Ok(())
    }
}
