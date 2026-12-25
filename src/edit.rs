//! Song edits shared by the editor and the Producer. Each function validates
//! its arguments, changes a `Project` in place and returns a short past-tense
//! label. On an error the project may be half edited: work on a clone.
#![allow(dead_code)]
#![allow(unused_imports)]

use crate::{dsp::analysis, editor::tools, files::Sample, model::*};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
pub mod arrange;
pub mod audio;
pub mod clips;
mod find;
pub mod instrument;
mod key;
pub mod lanes;
pub mod links;
mod lint;
pub mod lyrics;
pub use lint::problems;
pub mod midi;
pub mod patterns;
pub(crate) mod print;
pub mod rack;
pub mod racks;
pub mod sections;
pub mod takes;
#[cfg(test)]
mod tests;
pub use arrange::*;
pub use audio::*;
pub use clips::*;
pub use find::*;
pub use instrument::*;
pub use key::*;
pub use lanes::*;
pub use links::*;
pub use midi::*;
pub use patterns::*;
pub use rack::*;
pub use racks::*;
pub use sections::*;
pub use takes::*;

/// Zero-based track and clip indices.
pub type ClipId = (usize, usize);
fn track(p: &Project, i: usize) -> Result<&Track> {
    p.tracks
        .get(i)
        .with_context(|| format!("Choose an existing track instead of index {i}"))
}
fn clip(p: &Project, (i, j): ClipId) -> Result<&Clip> {
    track(p, i)?
        .clips
        .get(j)
        .with_context(|| format!("Choose an existing clip on track {}", i + 1))
}
fn selection(p: &Project, ids: &[ClipId], grouped: bool) -> Result<BTreeSet<ClipId>> {
    ensure!(!ids.is_empty(), "Select at least one clip");
    let mut set = BTreeSet::new();
    let mut groups = vec![];
    for &id in ids {
        let c = clip(p, id)?;
        set.insert(id);
        if grouped && let Some(g) = c.group {
            groups.push(g)
        }
    }
    if !groups.is_empty() {
        for (i, t) in p.tracks.iter().enumerate() {
            for (j, c) in t.clips.iter().enumerate() {
                if c.group.is_some_and(|g| groups.contains(&g)) {
                    set.insert((i, j));
                }
            }
        }
    }
    Ok(set)
}
fn done(p: &Project, label: &str, b: f32) -> Result<String> {
    p.validate()?;
    Ok(format!("{label} at bar {}", p.meter.bar_at(b)))
}
fn change(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    label: &str,
    mut f: impl FnMut(&mut Clip) -> Result<()>,
) -> Result<String> {
    let set = selection(p, ids, grouped)?;
    let b = clip(p, ids[0])?.start;
    for (i, j) in set {
        f(&mut p.tracks[i].clips[j])?
    }
    done(p, label, b)
}
fn range(a: f32, b: f32) -> Result<()> {
    ensure!(
        a >= 0. && b <= MAX_BEATS && b > a,
        "Choose increasing beats between 0 and 4096"
    );
    Ok(())
}
fn unit(s: f32) -> Result<()> {
    ensure!(
        (0.0..=1.).contains(&s),
        "Use a strength or swing between 0 and 1"
    );
    Ok(())
}
fn sample(p: &Project, c: &Clip) -> Result<usize> {
    c.sample
        .filter(|&i| i < p.samples.len())
        .context("Select a recorded audio clip")
}
