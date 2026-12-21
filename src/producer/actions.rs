use serde::Deserialize;
#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Play {
        from: Option<f32>,
        to: Option<f32>,
        tracks: Option<Vec<usize>>,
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
    Open {
        panel: String,
        track: Option<usize>,
        clip: Option<usize>,
    },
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
                | Self::Stop
                | Self::Seek { .. }
                | Self::Open { .. }
                | Self::Select { .. }
        )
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

impl Action {
    pub fn description(&self) -> String {
        match self {
            Self::Play { .. } => "Play".into(),
            Self::Stop => "Stop".into(),
            Self::Seek { beat } => format!("Seek to beat {beat}"),
            Self::Loop { enabled, .. } => {
                format!("Turn loop {}", if *enabled { "on" } else { "off" })
            }
            Self::Undo => "Undo".into(),
            Self::Redo => "Redo".into(),
            Self::Alternative { name, .. } => format!("Keep alternative · {name}"),
            Self::SaveVersion { name } => format!("Save version {name}"),
            Self::Branch { name } => format!("Start version {name}"),
            Self::Switch { name } => format!("Switch to {name}"),
            Self::Tag { name } => format!("Tag this moment {name}"),
            Self::RestoreVersion { title } => format!("Restore version {title}"),
            Self::Export { kind } => format!("Export {kind:?}"),
            Self::Open { panel, .. } => format!("Open {}", panel.replace('_', " ")),
            Self::Record { .. } => "Prepare recording".into(),
            Self::ImportAudio => "Import audio".into(),
            Self::Select { track, .. } => format!("Select track {}", track.saturating_add(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_allows_navigation_but_never_file_actions() {
        let raw = r#"{"message":"Ready","actions":[{"action":"play"},{"action":"seek","beat":4},{"action":"select","track":0},{"action":"open","panel":"settings"},{"action":"stop"},{"action":"undo"},{"action":"export","kind":"stems"},{"action":"import_audio"},{"action":"record"},{"action":"loop","enabled":false},{"action":"redo"},{"action":"save_version","name":"A"},{"action":"restore_version","title":"B"}]}"#;
        let project = crate::model::Project::demo();
        let p = crate::producer::Proposal::parse(raw, &project, true).unwrap();
        assert_eq!(p.actions.len(), 5);
        assert!(p.actions.iter().all(Action::read_only));
        assert_eq!(
            crate::producer::Proposal::parse(raw, &project, false)
                .unwrap()
                .actions
                .len(),
            13
        );
        assert!(
            serde_json::from_str::<Action>(r#"{"action":"export","kind":"mix","path":"bad"}"#)
                .is_err()
        );
    }
}
