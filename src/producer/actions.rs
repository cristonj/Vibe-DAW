use super::places::{Show, Tour};
use crate::model::{MAX_BEATS, Project};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MAX_LISTEN_SPOTS: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListenSpot {
    pub name: String,
    pub from: f32,
    pub to: f32,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
}

impl ListenSpot {
    pub fn validate(&self, project: &Project) -> Result<()> {
        let name = self.name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 80,
            "Give each listen spot a short name (up to 80 characters)"
        );
        ensure!(
            self.note.chars().count() <= 180,
            "Keep listen spot notes under 180 characters"
        );
        ensure!(
            self.from.is_finite()
                && self.to.is_finite()
                && self.from >= 0.
                && self.to - self.from >= 1.
                && self.to <= MAX_BEATS
                && self.from < project.beats(),
            "A listen spot needs at least one beat inside the song"
        );
        let first_bar = project.meter.bar_at(self.from);
        let last_bar = project.meter.bar_before(self.to).max(first_bar);
        ensure!(
            last_bar - first_bar < 16,
            "Listen spots may cover at most 16 bars"
        );
        let seconds = project.clock().span(self.from.into(), self.to.into());
        ensure!(
            seconds > 0. && seconds <= 30.5,
            "Listen spots may last at most 30 seconds"
        );
        for reference in [&self.before, &self.after].into_iter().flatten() {
            let r = reference.trim();
            ensure!(
                !r.is_empty() && r.chars().count() <= 128,
                "Invalid checkpoint or version reference in listen spot"
            );
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Play {
        from: Option<f32>,
        to: Option<f32>,
        tracks: Option<Vec<usize>>,
    },
    Listen {
        spots: Vec<ListenSpot>,
    },
    Stop,
    Seek {
        beat: f32,
    },
    #[serde(alias = "set_loop")]
    Loop {
        enabled: bool,
        from: Option<f32>,
        to: Option<f32>,
    },
    Undo,
    Redo,
    /// Only Vibe can attach audio and project data to a queued alternative.
    #[serde(skip)]
    Alternative {
        name: String,
        base: Box<crate::model::Project>,
        song: Box<crate::model::Project>,
        thread: String,
    },
    SaveVersion {
        name: String,
    },
    /// Starts a named version. Edits in the same response land on it.
    Branch {
        name: String,
    },
    Switch {
        name: String,
    },
    Tag {
        name: String,
    },
    RestoreVersion {
        #[serde(alias = "name")]
        title: String,
    },
    Export {
        kind: Export,
    },
    /// Goes somewhere and points at something there.
    #[serde(alias = "open")]
    Show(Show),
    Tour(Tour),
    Record {
        track: Option<usize>,
    },
    ImportAudio,
    Select {
        track: usize,
        clip: Option<usize>,
    },
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Export {
    Mix,
    Stems,
    Midi,
}
impl Action {
    pub fn read_only(&self) -> bool {
        matches!(
            self,
            Self::Play { .. }
                | Self::Listen { .. }
                | Self::Stop
                | Self::Seek { .. }
                | Self::Show(_)
                | Self::Tour(_)
                | Self::Select { .. }
        )
    }
    /// Passages to compare by ear in this action.
    pub fn spots(&self) -> &[ListenSpot] {
        match self {
            Self::Listen { spots } => spots,
            _ => &[],
        }
    }
    pub fn validate(&self, project: &Project) -> Result<()> {
        if let Self::Listen { spots } = self {
            ensure!(
                (1..=MAX_LISTEN_SPOTS).contains(&spots.len()),
                "Attach between 1 and {MAX_LISTEN_SPOTS} listen spots"
            );
            for spot in spots {
                spot.validate(project)?;
            }
        }
        Ok(())
    }
}

/// Creates any requested versions, so the edits that follow belong to them.
pub fn branch_first(
    actions: &mut Vec<Action>,
    versions: &mut crate::versions::Timeline,
    project: &crate::model::Project,
) {
    actions.retain(|a| {
        let Action::Branch { name } = a else {
            return true;
        };
        versions.change("branch".into(), name.clone(), "HEAD".into(), project);
        versions.move_head(name.clone());
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listen_spots_are_few_short_and_inside_the_song() {
        let project = Project::demo();
        let parse = |spots: serde_json::Value, ask| {
            let raw = serde_json::json!({"message":"Compare",
                "actions":[{"action":"listen","spots":spots}]});
            crate::producer::Proposal::parse(&raw.to_string(), &project, ask)
        };
        let spot = |from: f32, to: f32| serde_json::json!({"name":"Hook","from":from,"to":to});
        // Asking changes nothing, so it can offer older versions to compare too.
        let p = parse(serde_json::json!([spot(0., 16.)]), true).unwrap();
        assert_eq!(p.actions[0].spots().len(), 1);
        for bad in [
            serde_json::json!([]),
            serde_json::json!(vec![spot(0., 4.); 5]),
            // More than 16 bars, then more than 30 seconds at 96 BPM.
            serde_json::json!([spot(0., 80.)]),
            serde_json::json!([spot(0., 52.)]),
            serde_json::json!([spot(4., 4.5)]),
            serde_json::json!([spot(4000., 4004.)]),
            serde_json::json!([{"name":" ","from":0,"to":4}]),
            serde_json::json!([{"name":"Hook","from":0,"to":4,"after":""}]),
        ] {
            assert!(parse(bad.clone(), false).is_err(), "{bad}");
        }
    }
    #[test]
    fn read_only_allows_navigation_but_never_file_actions() {
        let raw = r#"{"message":"Ready","actions":[{"action":"play"},{"action":"seek","beat":4},{"action":"select","track":0},{"action":"open","panel":"settings"},{"action":"show","track":0,"highlight":["Pan"]},{"action":"stop"},{"action":"undo"},{"action":"export","kind":"stems"},{"action":"import_audio"},{"action":"record"},{"action":"loop","enabled":false},{"action":"redo"},{"action":"save_version","name":"A"},{"action":"restore_version","title":"B"}]}"#;
        let project = crate::model::Project::demo();
        let p = crate::producer::Proposal::parse(raw, &project, true).unwrap();
        assert_eq!(p.actions.len(), 6);
        assert!(p.actions.iter().all(Action::read_only));
        assert_eq!(
            crate::producer::Proposal::parse(raw, &project, false)
                .unwrap()
                .actions
                .len(),
            14
        );
        assert!(
            serde_json::from_str::<Action>(r#"{"action":"export","kind":"mix","path":"bad"}"#)
                .is_err()
        );
    }
}
