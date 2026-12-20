use super::*;

impl Studio {
    pub(in crate::studio) fn sync_before_switch(&mut self, action: Action) -> bool {
        let leaving = match action {
            Action::SwitchProject(i) | Action::Thread(i, _) | Action::NewThread(i) => {
                i != self.project_index()
            }
            Action::New
            | Action::Demo
            | Action::Open
            | Action::OpenCloud
            | Action::Fork
            | Action::ForkResult
            | Action::Close
            | Action::CloseProject => true,
            _ => false,
        };
        if !leaving
            || !self.dirty
            || self.path.is_some()
            || !self.projects.linked()
            || self.projects.account.is_empty()
            || self.projects.link.is_none()
            || self.projects.local_only
            || self.projects.blocked()
            || self.recording.open
            || self.auditioning
            || self.pending.is_some()
            || self.error.is_some()
        {
            return false;
        }
        if self.projects.saving() {
            return self.projects.defer_during_autosave(action);
        }
        if self.projects.busy() {
            return false;
        }
        self.projects.auto_saving = true;
        self.projects.auto_wait = Some(Instant::now());
        self.save_cloud(false, Some(action));
        self.projects.saving()
    }

    pub(super) fn autosave_cloud(&mut self, ctx: &Context) {
        if !self.dirty || !self.projects.linked() || self.path.is_some() {
            self.projects.auto_at = None;
            return;
        }
        if self.projects.busy()
            || self.projects.account.is_empty()
            || self.projects.local_only
            || self.projects.blocked()
            || self.file_job.is_some()
            || self.pending.is_some()
            || self.error.is_some()
            || self.action.is_some()
            || self.closing
            || self.recording.open
            || self.auditioning
            || ctx.input(|i| i.pointer.primary_down())
        {
            return;
        }
        let now = Instant::now();
        let deadline = *self.projects.auto_at.get_or_insert(now + CLOUD_IDLE);
        if now < deadline {
            ctx.request_repaint_after(deadline - now);
            return;
        }
        self.projects.auto_saving = true;
        self.save_cloud(false, None);
    }
}
