//! Render the Producer thread list and its sidebar controls.

use super::*;
use crate::panel::ThreadEdit;

#[test]
fn keyboard_navigation_on_either_dock() {
    for side in [panel::Side::Left, panel::Side::Right] {
        let ctx = Context::default();
        let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        studio.producer.example_busy();
        let first = studio.producer.id();
        studio.workspace_action(Action::New);
        studio.toggle_sidebar();
        let render = |studio: &mut Studio, events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 580.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| studio.thread_sidebar(ctx, side));
        };
        let press = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        render(&mut studio, vec![]);
        render(&mut studio, vec![Event::Text("no such thread".into())]);
        assert_eq!(studio.workspace.sidebar.query, "no such thread");
        render(&mut studio, vec![press(Key::Escape)]);
        assert!(studio.workspace.sidebar.query.is_empty());
        render(&mut studio, vec![press(Key::ArrowUp)]);
        assert_eq!(studio.workspace.sidebar.selected, Some(first));
        render(&mut studio, vec![press(Key::Enter)]);
        assert!(matches!(studio.action,Some(Action::Thread(0,id)) if id==first));
    }
}

#[derive(Default)]
pub(in crate::studio) struct Sidebar {
    open: bool,
    focus: bool,
    archived: bool,
    query: String,
    filter: String,
    selected: Option<u64>,
    rename: Option<(u64, String)>,
    confirm: Option<u64>,
    matches: std::collections::HashMap<u64, (usize, u64, bool)>,
}

impl Studio {
    pub(crate) fn toggle_sidebar(&mut self) {
        let s = &mut self.workspace.sidebar;
        s.open = !s.open || !self.show_producer || self.workspace.browser;
        s.focus = s.open;
        self.show_producer = true;
        self.workspace.browser = false;
    }

    pub(in crate::studio) fn thread_sidebar(&mut self, ctx: &Context, side: panel::Side) {
        if !self.workspace.sidebar.open || self.workspace.browser {
            return;
        }
        let mut s = std::mem::take(&mut self.workspace.sidebar);
        SidePanel::new(side, "producer thread column")
            .exact_width(212.)
            .resizable(false)
            .frame(frame(PANEL, 9, 12))
            .show(ctx, |ui| s.show(self, ui));
        self.workspace.sidebar = s;
    }
}

impl Sidebar {
    fn show(&mut self, studio: &mut Studio, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(title("Threads", 14.).color(ACCENT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Hide thread column").clicked() {
                    self.open = false
                }
                if ui
                    .ink_button("Browse")
                    .on_hover_text(shortcut!("All project threads · ", "P"))
                    .clicked()
                {
                    studio.open_threads()
                }
            });
        });
        let search = ui.id().with("find");
        // egui releases text focus on Escape before laying out this frame.
        let focused = ui.memory(|m| m.has_focus(search) || m.had_focus_last_frame(search));
        let key = |k| ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let navigating = focused && self.rename.is_none() && !Popup::is_any_open(ui.ctx());
        let down = navigating && key(Key::ArrowDown);
        let up = navigating && key(Key::ArrowUp);
        let enter = navigating && key(Key::Enter);
        let rename = navigating && key(Key::F2);
        let clear = navigating && key(Key::Escape);
        if clear {
            self.query.clear();
            self.confirm = None;
        }
        let field = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(search)
                .hint_text("Search threads")
                .char_limit(120)
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.focus) || clear || up || down {
            field.request_focus()
        }
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                search,
                EventFilter {
                    vertical_arrows: true,
                    escape: true,
                    ..Default::default()
                },
            )
        });
        let mut reset = field.changed() || clear;
        ui.horizontal(|ui| {
            for (archived, name) in [(false, "Threads"), (true, "Archived")] {
                if tab(ui, name, self.archived == archived).clicked() {
                    self.archived = archived;
                    reset = true;
                    field.request_focus();
                }
            }
        });
        if reset {
            self.filter = self.query.trim().to_lowercase();
            self.matches.clear();
            self.selected = None;
            self.confirm = None;
            self.rename = None;
        }
        ui.separator();
        let input = ui.input(|i| !i.events.is_empty());
        let mut rows = Vec::new();
        for index in 0..studio.project_count() {
            let (project, owner, _) = studio.project_at(index);
            for t in owner.list_threads(self.archived) {
                if !self.filter.is_empty() {
                    // Replies may arrive without input. Drafts and titles only
                    // need to be checked after UI events.
                    let turns = t.turn_count();
                    let hit = self
                        .matches
                        .entry(t.id())
                        .or_insert_with(|| (turns, t.stamp(), t.matches_query(&self.filter)));
                    if hit.0 != turns || (input && hit.1 != t.stamp()) {
                        *hit = (turns, t.stamp(), t.matches_query(&self.filter));
                    }
                    if !hit.2 {
                        continue;
                    }
                }
                rows.push((index, project.name.as_str(), t));
            }
        }
        // Choosing a thread swaps the owner. Keep its row under the pointer.
        rows.sort_unstable_by_key(|(index, _, t)| (*index, !t.favorite(), t.id()));
        let Some(last) = rows.len().checked_sub(1) else {
            label(ui, "No matching threads");
            return;
        };
        let target = self.selected.unwrap_or(studio.producer.id());
        let mut pos = rows.iter().position(|r| r.2.id() == target).unwrap_or(0);
        if up {
            pos = pos.saturating_sub(1)
        }
        if down {
            pos = (pos + 1).min(last)
        }
        let (index, _, current) = rows[pos];
        self.selected = Some(current.id());
        let mut open = enter.then_some((index, current.id()));
        if rename {
            self.rename = Some((current.id(), current.caption().into()));
        }
        let mut edit = None;
        ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 7.);
                let mut group = None;
                for (index, song, t) in rows {
                    if group != Some(index) {
                        group = Some(index);
                        ui.add_space(6.);
                        ui.add(
                            Label::new(
                                title(if song.is_empty() { "Untitled" } else { song }, 13.)
                                    .color(DIM),
                            )
                            .truncate(),
                        );
                    }
                    let id = t.id();
                    let selected = self.selected == Some(id);
                    let mut apply = |op| edit = Some((index, id, op));
                    if let Some((_, name)) = self.rename.as_mut().filter(|r| r.0 == id) {
                        let cancel = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                        let response = ui.add(
                            TextEdit::singleline(name)
                                .id_salt(("rename", id))
                                .char_limit(100),
                        );
                        if !response.has_focus() && !response.lost_focus() && !cancel {
                            response.request_focus();
                        }
                        if cancel || response.lost_focus() {
                            if !cancel {
                                apply(ThreadEdit::Rename(name.clone()));
                            }
                            self.rename = None;
                            self.focus = true;
                        }
                        continue;
                    }
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                    let mut body = r;
                    body.max.x -= 25.;
                    let hit = ui.interact(body, ui.id().with(id), Sense::click());
                    if selected && (up || down || reset) {
                        hit.scroll_to_me(None)
                    }
                    if ui.is_rect_visible(r) {
                        let p = ui.painter();
                        quiet_face(p, r, &hit, selected);
                        let (status, color) = match t.tag() {
                            Some(("Working", _)) => ("Running", MINT),
                            Some(("Done", _)) | None => ("Done", DIM),
                            _ => ("Needs review", AMBER),
                        };
                        let left = r.left_center();
                        p.circle_filled(left + vec2(8., 0.), 3., color);
                        let time = t.relative_time();
                        p.text(
                            body.right_center() - vec2(5., 0.),
                            Align2::RIGHT_CENTER,
                            time,
                            FontId::proportional(11.),
                            DIM,
                        );
                        clipped(
                            p,
                            left + vec2(17., 0.),
                            body.width() - 60.,
                            t.caption().trim(),
                            FontId::proportional(13.),
                            if t.favorite() { AMBER } else { ACCENT },
                        );
                        hit.clone()
                            .on_hover_text(format!("{} · {status}", t.caption()));
                    }
                    let mut start = hit.double_clicked();
                    if hit.clicked() || hit.secondary_clicked() {
                        self.selected = Some(id);
                        field.request_focus();
                        if hit.clicked() && !start {
                            open = Some((index, id))
                        }
                    }
                    let more = ui
                        .put(
                            Rect::from_min_max(body.right_top(), r.right_bottom()),
                            InkButton::new("…").frame_when_inactive(false),
                        )
                        .on_hover_text("Thread actions");
                    let mut actions = |ui: &mut Ui| {
                        start |= ui.ink_button("Rename").clicked();
                        if ui
                            .ink_button(if t.favorite() { "Unpin" } else { "Pin" })
                            .clicked()
                        {
                            apply(ThreadEdit::Pin);
                            ui.close();
                        }
                        if ui
                            .ink_button(if t.archived() { "Unarchive" } else { "Archive" })
                            .clicked()
                        {
                            apply(ThreadEdit::Archive);
                            ui.close();
                        }
                        if ui
                            .add_enabled(t.can_delete(), InkButton::new("Delete…"))
                            .on_disabled_hover_text("Finish active work first")
                            .clicked()
                        {
                            self.confirm = Some(id);
                            ui.close();
                        }
                        if start {
                            ui.close()
                        }
                    };
                    hit.context_menu(&mut actions);
                    Popup::menu(&more).show(actions);
                    if start {
                        self.rename = Some((id, t.caption().into()));
                    }
                    if self.confirm == Some(id) {
                        ui.horizontal(|ui| {
                            if ui.ink_button("Cancel").clicked() {
                                self.confirm = None
                            }
                            if ui.ink_button("Delete thread").clicked() {
                                edit = Some((index, id, ThreadEdit::Delete));
                                self.confirm = None;
                            }
                        });
                    }
                }
            });
        if let Some((index, id, op)) = edit {
            studio.thread_owner_mut(index).edit_thread(id, op);
        } else if let Some((index, id)) = open {
            studio.queue(Action::Thread(index, id));
        }
    }
}
