//! Group typing into one undo step, and hold a folder name until it is done.

use super::*;

/// A pause this long, in seconds, starts another undo step.
const PAUSE: f64 = 1.;

/// The text field whose edits share the open undo step.
#[derive(Clone, Copy)]
pub(super) struct Typing {
    field: Id,
    at: f64,
}

/// The text field with the keyboard. Other focused widgets do not count.
pub(super) fn field(ctx: &Context) -> Option<Id> {
    let id = ctx.memory(|m| m.focused())?;
    TextEdit::load_state(ctx, id).map(|_| id)
}

/// A folder name being typed. Tracks regroup when it is finished, not per letter.
#[derive(Clone, Default)]
struct FolderDraft {
    tracks: Vec<u64>,
    text: String,
    drawn: u64,
    done: bool,
}
fn draft_id() -> Id {
    Id::new("folder draft")
}

pub(crate) fn folder_field(ui: &mut Ui, tracks: Vec<u64>, current: &str) {
    let ctx = ui.ctx().clone();
    let draft = ctx
        .data(|d| d.get_temp::<FolderDraft>(draft_id()))
        .filter(|d| d.tracks == tracks);
    let mut text = draft
        .as_ref()
        .map_or_else(|| current.to_owned(), |d| d.text.clone());
    let hit = crate::skin::field(ui, &mut text, 170., 64);
    if draft.is_some() || hit.changed() {
        let draft = FolderDraft {
            tracks,
            text,
            drawn: ctx.cumulative_pass_nr(),
            done: hit.lost_focus(),
        };
        ctx.data_mut(|d| d.insert_temp(draft_id(), draft));
        ctx.request_repaint();
    }
}

impl Studio {
    /// Apply a folder name after Enter, a click elsewhere or a closed menu.
    pub(super) fn settle_folder(&mut self, ctx: &Context) {
        let Some(draft) = ctx.data(|d| d.get_temp::<FolderDraft>(draft_id())) else {
            return;
        };
        // A queued action may switch songs, so it must not outrun the name.
        if !draft.done && draft.drawn == ctx.cumulative_pass_nr() && self.action.is_none() {
            return;
        }
        ctx.data_mut(|d| d.remove::<FolderDraft>(draft_id()));
        let mut renamed = false;
        for t in &mut self.project.tracks {
            if draft.tracks.contains(&t.id.0) && t.folder != draft.text {
                t.folder.clone_from(&draft.text);
                renamed = true;
            }
        }
        if renamed {
            self.status = "Changed folder".into();
        }
    }

    /// Whether this change belongs to the text being typed. A new field or a
    /// pause closes the step before it.
    pub(super) fn group_typing(&mut self, ctx: &Context, field: Option<Id>) -> bool {
        let at = ctx.input(|i| i.time);
        let same = match (self.typing, field) {
            (Some(old), Some(id)) => old.field == id && at - old.at < PAUSE,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.history.finish();
        }
        self.typing = field.map(|field| Typing { field, at });
        field.is_some()
    }
}
