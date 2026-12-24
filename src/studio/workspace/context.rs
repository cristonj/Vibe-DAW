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

fn plan(ctx: &Context, mut steps: Vec<Step>) {
    steps.reverse();
    ctx.data_mut(|d| d.insert_temp(Id::new("tab-actions"), steps));
    ctx.request_repaint();
}

impl Studio {
    pub(in crate::studio) fn tab_info(&self, i: usize) -> (u64, Option<&std::path::Path>) {
        if i == self.project_index() {
            (self.workspace.id, self.path.as_deref())
        } else {
            let t = &self.workspace.parked[self.workspace.offset(i)];
            (t.id, t.path.as_deref())
        }
    }
    /// What tells this tab from others with the same name.
    pub(in crate::studio) fn tab_places(&self) -> Vec<Option<String>> {
        let tabs: Vec<_> = (0..self.project_count())
            .map(|i| {
                let name = self.project_at(i).0.name.trim();
                let version = match self.project_version(i) {
                    "Main" => "",
                    version => version,
                };
                (format!("{name}\n{version}"), self.tab_info(i).1)
            })
            .collect();
        super::labels::places(&tabs, |p| self.projects.recent.edited(p))
    }
    /// Show a tab while it closes, so the save prompt is about the song on
    /// screen, and then come back to this one.
    fn close_steps(&self, id: u64) -> Vec<Step> {
        if id == self.workspace.id {
            vec![Step::Close(id)]
        } else {
            vec![
                Step::Switch(id),
                Step::Close(id),
                Step::Switch(self.workspace.id),
            ]
        }
    }
    pub(in crate::studio) fn close_tab(&self, ctx: &Context, id: u64) {
        plan(ctx, self.close_steps(id));
    }
    pub(in crate::studio) fn tab_menu(&self, hit: &eframe::egui::Response, i: usize) {
        hit.context_menu(|ui| {
            let (id, path) = self.tab_info(i);
            let mut steps = Vec::new();
            if item(ui, "Close", &self.key_hint(Command::Close), None) {
                steps = self.close_steps(id)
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
            let reveal = if cfg!(windows) {
                "Reveal file in Explorer"
            } else if cfg!(target_os = "macos") {
                "Reveal file in Finder"
            } else {
                "Show in folder"
            };
            if let Some(path) = path
                && item(ui, reveal, "", None)
            {
                let _ = crate::studio::exports::reveal(path);
            }
            if !steps.is_empty() {
                plan(ui.ctx(), steps);
            }
        });
    }
    pub(in crate::studio) fn advance_tab_menu(&mut self, ctx: &Context) {
        let key = Id::new("tab-actions");
        let Some(mut steps) = ctx.data_mut(|d| d.remove_temp::<Vec<Step>>(key)) else {
            return;
        };
        if self.error.is_some() {
            return;
        }
        if self.pending.is_some() {
            // Whatever the answer is, only coming back is left to do.
            steps.truncate(usize::from(matches!(steps.first(), Some(Step::Switch(_)))));
        }
        // A close can wait for an answer, a save or a recovery copy. Switching
        // tabs before it is done would close the wrong song.
        if self.pending.is_some()
            || self.action.is_some()
            || self.file_job.is_some()
            || self.projects.saving()
            || self.workspace.recovery.waiting()
        {
            if !steps.is_empty() {
                ctx.data_mut(|d| d.insert_temp(key, steps));
            }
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
