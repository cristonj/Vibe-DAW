use super::places::{Show, Tour};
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
                | Self::Stop
                | Self::Seek { .. }
                | Self::Show(_)
                | Self::Tour(_)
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

#[cfg(test)]
mod tests {
    use super::*;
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
