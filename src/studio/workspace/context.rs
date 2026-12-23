//! Route project context menu choices to workspace actions.

use super::*;
use crate::editor::context::item;
use shortcuts::Command;

#[derive(Clone)]
enum Step {
    Switch(u64),
    Close(u64),
    Fork(u64),
}

impl Studio {
    fn tab_info(&self, i: usize) -> (u64, Option<&std::path::Path>) {
        if i == self.project_index() {
            (self.workspace.id, self.path.as_deref())
        } else {
            let t = &self.workspace.parked[self.workspace.offset(i)];
            (t.id, t.path.as_deref())
        }
    }
    pub(in crate::studio) fn tab_menu(&self, hit: &eframe::egui::Response, i: usize) {
        hit.context_menu(|ui| {
            let (id, path) = self.tab_info(i);
            let mut steps = Vec::new();
            if item(ui, "Close", &self.key_hint(Command::Close), None) {
                steps.extend([Step::Switch(id), Step::Close(id)])
            }
            for (caption, start) in [("Close others", 0), ("Close to the right", i + 1)] {
                let targets: Vec<_> = (start..self.project_count()).filter(|&k| k != i).collect();
                let reason = if targets.is_empty() {
                    Some("No matching tabs")
                } else if targets.iter().any(|&k| {
                    let (_, p, dirty) = self.project_at(k);
                    dirty || p.has_work() || self.temporary_threads(k)
                }) {
                    Some("Save changes and finish active threads, or close tabs individually")
                } else {
                    None
                };
                if item(ui, caption, "", reason) {
                    for k in targets.into_iter().rev() {
                        let target = self.tab_info(k).0;
                        steps.extend([Step::Switch(target), Step::Close(target)])
                    }
                    steps.push(Step::Switch(id))
                }
            }
            ui.separator();
            if item(ui, "Duplicate project", &self.key_hint(Command::Fork), None) {
                steps.extend([Step::Switch(id), Step::Fork(id)])
            }
            #[cfg(windows)]
            if let Some(path) = path
                && item(ui, "Reveal file in Explorer", "", None)
            {
                let _ = std::process::Command::new("explorer.exe")
                    .arg("/select,")
                    .arg(path)
                    .spawn();
            }
            #[cfg(not(windows))]
            let _ = path;
            if !steps.is_empty() {
                steps.reverse();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("tab-actions"), steps));
            }
        });
    }
    pub(in crate::studio) fn advance_tab_menu(&mut self, ctx: &Context) {
        let key = Id::new("tab-actions");
        let Some(mut steps) = ctx.data_mut(|d| d.remove_temp::<Vec<Step>>(key)) else {
            return;
        };
        if self.pending.is_some() || self.error.is_some() || self.action.is_some() {
            return;
        }
        if self.projects.saving() {
            ctx.data_mut(|d| d.insert_temp(key, steps));
            return;
        }
        while let Some(step) = steps.pop() {
            let action = match step {
                Step::Switch(id) if id == self.workspace.id => continue,
                Step::Switch(id) => {
                    let Some(k) = (0..self.project_count()).find(|&k| self.tab_info(k).0 == id)
                    else {
                        return;
                    };
                    Action::SwitchProject(k)
                }
                Step::Close(id) if id == self.workspace.id => Action::CloseProject,
                Step::Fork(id) if id == self.workspace.id => Action::Fork,
                _ => return,
            };
            self.queue(action);
            if !steps.is_empty() {
                ctx.data_mut(|d| d.insert_temp(key, steps));
                ctx.request_repaint()
            }
            break;
        }
    }
}
