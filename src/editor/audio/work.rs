//! One audio edit at a time renders beside the interface. A finished edit is
//! merged with what was changed meanwhile, unless it used what was changed.
use super::*;
use crate::{
    files::Sample,
    mixer::Loudness,
    work::{Progress, Work},
};
use anyhow::{Result, bail};

/// The parts of the song an edit is made from.
pub(crate) enum Reads {
    /// These clips' recordings with their trims and stretching.
    Sources(Vec<u64>),
    /// These clips as they are, and the song's tempo.
    Clips(Vec<u64>),
    /// A track before its fader.
    Dry(u64),
    /// What tracks sound like through their channels and buses, with all of
    /// their clips or only some.
    Mix(Vec<u64>, Option<Vec<u64>>),
    Nothing,
}
/// Leave out what cannot be heard.
fn plain(c: &mut Clip) {
    c.name.clear();
    (c.tint, c.link, c.group) = (None, None, None);
}
impl Reads {
    pub(super) fn same(&self, before: &Project, now: &Project) -> bool {
        let (a, b) = (self.heard(before), self.heard(now));
        a.is_some() && a == b
    }
    /// Only what this uses, in an order that does not follow the arrangement.
    fn heard(&self, p: &Project) -> Option<(Project, Vec<*const Sample>)> {
        let clip = |id: &u64| {
            p.tracks
                .iter()
                .flat_map(|t| &t.clips)
                .find(|c| c.id.0 == *id)
        };
        let mut song = Project {
            bpm: p.bpm,
            meter: p.meter.clone(),
            tempo: p.tempo.clone(),
            swing: p.swing,
            grooves: p.grooves.clone(),
            ..Default::default()
        };
        match self {
            Self::Nothing => {}
            Self::Sources(ids) => {
                song = Project::default();
                let mut t = Track::new("", Sound::Audio);
                for id in ids {
                    let c = clip(id)?;
                    let mut out = Clip::new("", 0., 1.);
                    (out.sample, out.offset, out.reverse) = (c.sample, c.offset, c.reverse);
                    out.loop_region = c.loop_region;
                    out.time = c.time.clone();
                    t.clips.push(out);
                }
                song.tracks.push(t);
            }
            Self::Clips(ids) => {
                let mut t = Track::new("", Sound::Audio);
                for id in ids {
                    let mut c = clip(id)?.clone();
                    plain(&mut c);
                    t.clips.push(c);
                }
                song.tracks.push(t);
            }
            Self::Dry(id) => {
                let mut t = p.tracks.iter().find(|t| t.id.0 == *id)?.clone();
                t.routing = Routing::default();
                (t.volume_db, t.pan, t.mute) = (0., 0., false);
                let faders = [AutomationTarget::Volume, AutomationTarget::Pan];
                t.automation.0.retain(|l| !faders.contains(&l.target));
                song.tracks.push(t);
            }
            Self::Mix(ids, clips) => {
                let mut used = vec![];
                for id in ids {
                    used.push(p.tracks.iter().position(|t| t.id.0 == *id)?);
                }
                for id in clips.iter().flatten() {
                    clip(id)?;
                }
                // Follow outputs, sends and the tracks that duck these.
                let mut n = 0;
                while n < used.len() {
                    let mut routing = p.tracks[used[n]].routing;
                    for i in routing.destinations() {
                        if let Some(i) = *i
                            && i < p.tracks.len()
                            && !used.contains(&i)
                        {
                            used.push(i);
                        }
                    }
                    n += 1;
                }
                used.sort_by_key(|&i| p.tracks[i].id.0);
                for &i in &used {
                    let mut t = p.tracks[i].clone();
                    if ids.contains(&t.id.0) {
                        t.mute = false;
                    }
                    if let Some(clips) = clips {
                        t.clips.retain(|c| clips.contains(&c.id.0));
                    }
                    song.tracks.push(t);
                }
                song.remap(|i| used.iter().position(|&x| x == i));
            }
        }
        for t in &mut song.tracks {
            t.name.clear();
            t.folder.clear();
            (t.tint, t.strip_color, t.solo) = (None, None, false);
            t.clips.iter_mut().for_each(plain);
        }
        let mut samples = vec![];
        for i in song.sample_refs() {
            samples.push(Arc::as_ptr(p.samples.get(*i)?));
            *i = 0;
        }
        Some((song, samples))
    }
}

/// Puts a change that was tried on `before` into the song.
pub(super) fn land(
    s: &mut Studio,
    label: &str,
    reads: Reads,
    again: Option<Again>,
    before: Arc<Project>,
    song: Box<Project>,
    message: String,
) {
    let edit = Edit {
        before,
        reads,
        again,
    };
    finish(s, label.into(), s.tab(), edit, song, message);
}
/// Starts the same work on the song as it is now.
pub(super) type Again = Arc<dyn Fn(&Studio)>;
pub(crate) fn again(run: impl Fn(&Studio) + 'static) -> Option<Again> {
    Some(Arc::new(run))
}
struct Edit {
    before: Arc<Project>,
    reads: Reads,
    again: Option<Again>,
}
enum Outcome {
    Song(Box<Project>, String),
    Loudness(Box<Loudness>),
}
struct Job {
    work: Work<Outcome>,
    /// The open song it belongs to.
    tab: u64,
    /// None measures without changing the song.
    edit: Option<Edit>,
}
/// A finished edit made from something that has changed since.
struct Held {
    label: String,
    tab: u64,
    edit: Edit,
    song: Box<Project>,
    message: String,
    /// Landing it was tried and clashed.
    clash: bool,
}
#[derive(Default)]
pub(crate) struct Slot {
    job: Option<Job>,
    held: Option<Held>,
    refused: String,
}
impl Slot {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    /// Whether another job may start. Says so when it may not.
    fn free(&mut self) -> bool {
        if let Some(job) = &self.job {
            self.refused = format!(
                "{} is still running. Finish or cancel it first.",
                job.work.label
            );
        }
        self.job.is_none()
    }
}

/// Clips by their lasting IDs. Their places can change while a job runs.
pub(super) fn uids(s: &Studio, ids: &[edit::ClipId]) -> Vec<u64> {
    let clip = |&(i, j): &edit::ClipId| Some(s.project.tracks.get(i)?.clips.get(j)?.id.0);
    ids.iter().filter_map(clip).collect()
}
/// Where those clips are now, without the ones that are gone.
pub(super) fn find(s: &Studio, uids: &[u64]) -> Vec<edit::ClipId> {
    let place = |id: &u64| {
        s.project.tracks.iter().enumerate().find_map(|(i, t)| {
            let j = t.clips.iter().position(|c| c.id.0 == *id)?;
            Some((i, j))
        })
    };
    uids.iter().filter_map(place).collect()
}
pub(crate) fn start(
    s: &Studio,
    label: &str,
    reads: Reads,
    again: Option<Again>,
    work: impl FnOnce(&mut Project, &Progress) -> Result<String> + Send + 'static,
) {
    let mut slot = s.edits.borrow_mut();
    if !slot.free() {
        return;
    }
    let before = Arc::new(s.project.clone());
    let mut song = (*before).clone();
    slot.held = None;
    slot.job = Some(Job {
        work: Work::spawn(label, move |progress| {
            let message = work(&mut song, progress)?;
            progress.check()?;
            song.validate()?;
            // Merging compares recordings by hash. Take that time here.
            for sample in &song.samples {
                sample.source_hash();
            }
            Ok(Outcome::Song(Box::new(song), message))
        }),
        tab: s.tab(),
        edit: Some(Edit {
            before,
            reads,
            again,
        }),
    });
}
pub(crate) fn measure(
    s: &Studio,
    work: impl FnOnce(Project, &Progress) -> Result<Loudness> + Send + 'static,
) {
    let mut slot = s.edits.borrow_mut();
    if slot.free() {
        let song = s.project.clone();
        slot.job = Some(Job {
            work: Work::spawn("Measuring loudness", move |progress| {
                Ok(Outcome::Loudness(Box::new(work(song, progress)?)))
            }),
            tab: s.tab(),
            edit: None,
        });
    }
}

/// The song with a finished edit in it. Fails when both changed one thing.
fn merged(before: &Project, song: Project, now: &Project) -> Result<Project> {
    let untouched = before == now
        && before.tracks.len() == now.tracks.len()
        && before
            .tracks
            .iter()
            .zip(&now.tracks)
            .all(|(a, b)| a.same_identity(b));
    if untouched {
        return Ok(song);
    }
    let (song, report) = crate::versions::land(before, &song, now);
    if !report.conflicts.is_empty() || report.alternates > 0 {
        bail!("Your edits since then clash with it.");
    }
    song.validate()?;
    Ok(song)
}
fn finish(
    s: &mut Studio,
    label: String,
    tab: u64,
    edit: Edit,
    song: Box<Project>,
    message: String,
) {
    let hold = |edit, song, message, clash| Held {
        label,
        tab,
        edit,
        song,
        message,
        clash,
    };
    if !edit.reads.same(&edit.before, &s.project) {
        s.edits.borrow_mut().held = Some(hold(edit, song, message, false));
        return;
    }
    match merged(&edit.before, (*song).clone(), &s.project) {
        Ok(song) => {
            s.project = song;
            s.status = message;
            s.failure = None;
            s.repair_selection();
        }
        Err(e) => {
            let held = hold(edit, song, message, true);
            s.failure = Some(format!("{}: {e:#}", held.label));
            s.edits.borrow_mut().held = Some(held);
        }
    }
}
/// Collect finished work, and show what is running or waiting for an answer.
pub(crate) fn poll(ctx: &Context, s: &mut Studio) {
    let refused = std::mem::take(&mut s.edits.borrow_mut().refused);
    if !refused.is_empty() {
        s.status = refused;
    }
    if let Some(job) = s.edits.take().keep(s) {
        running(ctx, s, job);
    }
    held(ctx, s);
}
impl Slot {
    /// Puts back everything but the job, which the caller looks at.
    fn keep(mut self, s: &Studio) -> Option<Job> {
        let job = self.job.take();
        // A result cannot go into a song that was closed.
        if self.held.as_ref().is_some_and(|h| !s.has_tab(h.tab)) {
            self.held = None;
        }
        s.edits.replace(self);
        job.filter(|j| {
            let open = s.has_tab(j.tab);
            if !open {
                j.work.progress.cancel();
            }
            open
        })
    }
}
fn running(ctx: &Context, s: &mut Studio, job: Job) {
    let progress = &job.work.progress;
    // Wait for its own song to be in front before changing it.
    let result = (job.tab == s.tab()).then(|| job.work.poll()).flatten();
    let Some(result) = result else {
        let mut cancel = false;
        notice_window(ctx, Id::new("audio-work"), &job.work.label, |ui| {
            let note = progress.note();
            if !note.is_empty() {
                ui.label(note);
            }
            ui.horizontal(|ui| {
                ui.add(
                    ProgressBar::new(progress.get())
                        .desired_width(140.)
                        .show_percentage(),
                );
                cancel = ui.ink_button("Cancel").clicked();
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
        if cancel {
            progress.cancel();
            s.status = "Cancelled".into();
        } else {
            s.edits.borrow_mut().job = Some(job);
        }
        return;
    };
    match result {
        Ok(Outcome::Loudness(l)) => {
            s.inserts.panel.levels = Some(*l);
            s.failure = None;
        }
        Ok(Outcome::Song(song, message)) => {
            if let Some(edit) = job.edit {
                finish(s, job.work.label, job.tab, edit, song, message);
            }
        }
        Err(e) => s.failure = Some(format!("{}: {e:#}", job.work.label)),
    }
}
fn held(ctx: &Context, s: &mut Studio) {
    let Some(h) = s.edits.borrow_mut().held.take() else {
        return;
    };
    if h.tab != s.tab() {
        s.edits.borrow_mut().held = Some(h);
        return;
    }
    let (mut anyway, mut again, mut discard) = (false, false, false);
    notice_window(ctx, Id::new("audio-work-held"), &h.label, |ui| {
        ui.label(if h.clash {
            "Your edits since it started clash with the result."
        } else {
            "What it was made from changed while it ran."
        });
        ui.horizontal(|ui| {
            anyway = !h.clash && ui.ink_button("Use it anyway").clicked();
            again = h.edit.again.is_some() && ui.ink_button("Run again").clicked();
            discard = ui.ink_button("Discard").clicked();
        });
    });
    if anyway {
        let edit = Edit {
            reads: Reads::Nothing,
            ..h.edit
        };
        finish(s, h.label, h.tab, edit, h.song, h.message);
    } else if again {
        s.failure = None;
        if let Some(run) = h.edit.again {
            run(s);
        }
        if !s.edits.borrow().busy() {
            s.status = "The clip or track is gone".into();
        }
    } else if !discard {
        s.edits.borrow_mut().held = Some(h);
    }
}
#[cfg(test)]
mod tests;
