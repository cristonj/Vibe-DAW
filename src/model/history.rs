use super::*;

/// What the user last picked. A clip can be shown in the editor without being
/// picked, and keys such as Delete act only on the pick.
#[derive(Default, Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Picked {
    #[default]
    Nothing,
    Track,
    Clip,
}

/// Indices into one project snapshot, from track to optional clip and note.
#[derive(Default, Clone, Copy)]
pub struct Selection {
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
    pub picked: Picked,
}

/// Primary focus plus selected note indices and (track, clip) pairs for undo.
#[derive(Default)]
pub struct EditorSelection {
    pub version: Option<String>,
    pub primary: Selection,
    pub notes: std::collections::BTreeSet<usize>,
    pub clips: std::collections::BTreeSet<(usize, usize)>,
}

impl From<Selection> for EditorSelection {
    fn from(primary: Selection) -> Self {
        Self {
            primary,
            ..Default::default()
        }
    }
}

/// Undo and redo snapshots with their selections. Grouped edits share one undo point.
#[derive(Default)]
pub struct History {
    before: Vec<(Project, EditorSelection)>,
    after: Vec<(Project, EditorSelection)>,
    grouping: bool,
    /// The Producer turn that owns the newest undo point.
    turn: Option<u64>,
    pub versions: crate::versions::Timeline,
}
const UNDO_LIMIT: usize = 64;

impl History {
    pub fn record(&mut self, old: Project, selection: impl Into<EditorSelection>, group: bool) {
        if !self.grouping || !group {
            if self.before.len() >= UNDO_LIMIT {
                self.before.remove(0);
            }
            self.before.push((old, selection.into()));
        }
        self.grouping = group;
        self.turn = None;
        self.after.clear();
    }
    /// Everything one Producer turn lands in a row is a single undo point.
    /// An edit by the musician in between starts another.
    pub fn record_turn(&mut self, old: Project, selection: impl Into<EditorSelection>, turn: u64) {
        if self.turn != Some(turn) {
            self.record(old, selection, false);
        }
        self.turn = Some(turn);
        self.grouping = false;
        self.after.clear();
    }
    /// Drops the turn's undo point when it left the song as it was.
    pub fn forget_turn(&mut self, turn: u64) {
        if self.turn == Some(turn) {
            self.before.pop();
            self.turn = None;
        }
    }
    /// The Producer turn that one undo would take back.
    pub fn newest_turn(&self) -> Option<u64> {
        self.turn
    }
    pub fn finish(&mut self) {
        self.grouping = false
    }
    /// Saving a copy assigns its identity outside the edit history. Carry it
    /// across musical undo and redo, preserving explicit edits to other titles.
    pub fn rename_copy(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        for (step, _) in self.before.iter_mut().chain(&mut self.after) {
            if step.name == old {
                new.clone_into(&mut step.name);
            }
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }
    pub fn step(
        &mut self,
        project: &mut Project,
        selection: impl Into<EditorSelection>,
        redo: bool,
    ) -> Option<EditorSelection> {
        self.finish();
        self.turn = None;
        let (from, to) = if redo {
            (&mut self.after, &mut self.before)
        } else {
            (&mut self.before, &mut self.after)
        };
        let (p, restore) = from.pop()?;
        let mut selection = selection.into();
        if let Some(name) = &restore.version {
            selection.version = Some(self.versions.status.current.clone());
            self.versions.move_head(name.clone());
        }
        to.push((std::mem::replace(project, p), selection));
        Some(restore)
    }
}
