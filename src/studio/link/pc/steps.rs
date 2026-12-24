//! Undo for changes made from a phone, and for the ones the computer made since
//! the phone last looked. Each step is a whole song. Songs share their audio.
use super::*;
use crate::model::Project;
use std::collections::HashMap;

const STEPS: usize = 30;
const SONGS: usize = 4;
const KEEP: Duration = Duration::from_secs(3600);
/// Fader moves this close together undo as one.
const SAME: Duration = Duration::from_secs(4);
pub(super) const ELSEWHERE: &str = "Changes on the computer";

/// What a save does to the steps.
#[derive(Clone, PartialEq)]
pub(super) enum Kind {
    /// The label, and a key that lets quick repeats undo as one.
    Edit(String, Option<String>),
    Undo,
    Redo,
}
pub(super) struct Change {
    pub(super) kind: Kind,
    /// The revision and song this change started from.
    pub(super) from: Value,
    pub(super) song: Project,
}
struct Step {
    label: String,
    key: Option<String>,
    song: Project,
}
struct Steps {
    /// The revision these steps lead away from.
    at: Value,
    back: Vec<Step>,
    ahead: Vec<Step>,
    used: Instant,
}
#[derive(Default)]
pub(super) struct Undo(HashMap<String, Steps>);

/// Two decoded copies of one recording cost twice the memory. Keep the one the
/// steps already hold.
pub(super) fn share(new: &mut Project, old: &Project) {
    for sample in &mut new.samples {
        let twin = old.samples.iter().find(|s| {
            !Arc::ptr_eq(s, sample)
                && s.encoded_len() == sample.encoded_len()
                && s.rate == sample.rate
                && s.source_bytes() == sample.source_bytes()
        });
        if let Some(twin) = twin {
            *sample = twin.clone();
        }
    }
}

impl Undo {
    fn steps(&mut self, id: &str, at: &Value) -> &mut Steps {
        if self.0.len() >= SONGS && !self.0.contains_key(id) {
            let oldest = self.0.iter().min_by_key(|(_, s)| s.used);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                self.0.remove(&oldest);
            }
        }
        let fresh = || Steps {
            at: at.clone(),
            back: vec![],
            ahead: vec![],
            used: Instant::now(),
        };
        let steps = self.0.entry(id.into()).or_insert_with(fresh);
        if steps.at != *at {
            *steps = fresh();
        }
        steps
    }
    pub(super) fn committed(&mut self, id: &str, change: Change, now: &Value) {
        let Change { kind, from, song } = change;
        let steps = self.steps(id, &from);
        let recent = steps.used.elapsed() < SAME;
        match kind {
            Kind::Edit(label, key) => {
                steps.ahead.clear();
                let again = recent
                    && key.is_some()
                    && steps.back.last().is_some_and(|step| step.key == key);
                if !again {
                    steps.back.push(Step { label, key, song });
                }
                if steps.back.len() > STEPS {
                    steps.back.remove(0);
                }
            }
            Kind::Undo | Kind::Redo => {
                let undo = kind == Kind::Undo;
                let (out, into) = if undo {
                    (&mut steps.back, &mut steps.ahead)
                } else {
                    (&mut steps.ahead, &mut steps.back)
                };
                if let Some(step) = out.pop() {
                    into.push(Step {
                        label: step.label,
                        key: None,
                        song,
                    });
                }
            }
        }
        steps.at = now.clone();
        steps.used = Instant::now();
    }
    /// The file changed on the computer. The song from before is still here.
    pub(super) fn replaced(&mut self, id: &str, from: Value, song: Project, now: &Value) {
        if from != *now {
            let kind = Kind::Edit(ELSEWHERE.into(), Some(ELSEWHERE.into()));
            self.committed(id, Change { kind, from, song }, now);
        }
    }
    /// The song one step away from this revision.
    pub(super) fn step(&self, id: &str, at: &Value, redo: bool) -> Result<Project> {
        self.0
            .get(id)
            .filter(|s| s.at == *at)
            .and_then(|s| if redo { &s.ahead } else { &s.back }.last())
            .map(|step| step.song.clone())
            .context(if redo {
                "Nothing left to redo."
            } else {
                "Nothing left to undo here. Undo on the computer can go back further."
            })
    }
    /// What Undo and Redo would do, for the phone's buttons.
    pub(super) fn describe(&self, id: &str, song: &mut Value) {
        let steps = self.0.get(id).filter(|s| s.at == song["revision"]);
        let last = |all: &[Step]| all.last().map(|step| step.label.clone());
        song["undo"] = json!(steps.and_then(|s| last(&s.back)));
        song["redo"] = json!(steps.and_then(|s| last(&s.ahead)));
    }
    pub(super) fn rest(&mut self) {
        self.0.retain(|_, s| s.used.elapsed() < KEEP);
    }
    pub(super) fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }
}
