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
    working: bool,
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
            .default_width(272.)
            .width_range(216.0..=(ctx.screen_rect().width() * 0.32).clamp(216., 420.))
            .resizable(true)
            .frame(frame(PANEL, 9, 12))
            .show(ctx, |ui| {
                console_panel(ui, vec2(9., 12.), PANEL);
                s.show(self, ui)
            });
        self.workspace.sidebar = s;
    }
}

impl Sidebar {
    fn show(&mut self, studio: &mut Studio, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(title("Projects", 15.).color(FG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Hide thread column").clicked() {
                    self.open = false
                }
                if ui
                    .add(InkButton::new(title("Browse", 12.).color(DIM)).frame_when_inactive(false))
                    .on_hover_text(shortcut!("All project threads · ", "P"))
                    .clicked()
                {
                    studio.open_threads()
                }
            });
        });
        let search = ui.id().with("thread search");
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
        let (_, changed) = super::search(
            ui,
            &mut self.query,
            std::mem::take(&mut self.focus) || clear || up || down,
            "Search projects and threads",
        );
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
        let mut reset = changed || clear;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (archived, working, name) in [
                (false, false, "All"),
                (false, true, "Working"),
                (true, false, "Archived"),
            ] {
                if tab(
                    ui,
                    name,
                    self.archived == archived && self.working == working,
                )
                .clicked()
                {
                    self.archived = archived;
                    self.working = working;
                    reset = true;
                    ui.memory_mut(|m| m.request_focus(search));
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
                if self.working && !t.is_working() {
                    continue;
                }
                if !self.filter.is_empty() && !project.name.to_lowercase().contains(&self.filter) {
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
        let mut new_thread = None;
        ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 7.);
                let mut group = None;
                for (index, _, t) in rows {
                    if group != Some(index) {
                        group = Some(index);
                        ui.add_space(6.);
                        let (project, _, dirty) = studio.project_at(index);
                        if project_header(ui, index, project, dirty) {
                            new_thread = Some(index);
                        }
                    }
                    let id = t.id();
                    let selected = self.selected == Some(id);
                    let mut apply = |op| edit = Some((index, id, op));
                    if let Some((_, name)) = self.rename.as_mut().filter(|r| r.0 == id) {
                        let cancel = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                        let response = ui.add(input_box(
                            TextEdit::singleline(name)
                                .id_salt(("rename", id))
                                .char_limit(100),
                            false,
                        ));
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
                        ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::hover());
                    let mut body = r;
                    body.max.x -= 25.;
                    let hit = ui.interact(body, ui.id().with(id), Sense::click());
                    if selected && (up || down || reset) {
                        hit.scroll_to_me(None)
                    }
                    if ui.is_rect_visible(r) {
                        let p = ui.painter();
                        let face = quiet_face(p, r, &hit, selected);
                        let (status, ink) = t.tag().unwrap_or(("", DIM));
                        let x = r.left() + 28.;
                        let y = face.center().y;
                        let width = body.right() - x - 5.;
                        if t.favorite() {
                            icon(p, pos2(r.left() + 13., y), Icon::Bookmark, AMBER);
                        } else if !status.is_empty() || selected {
                            p.circle_filled(
                                pos2(r.left() + 13., y),
                                3.,
                                if status.is_empty() { ACCENT } else { ink },
                            );
                        }
                        clipped(
                            p,
                            pos2(x, y - 9.),
                            width,
                            t.caption().lines().next().unwrap_or_default(),
                            bold(13.),
                            if selected { FG } else { ACCENT },
                        );
                        let age = t.relative_time();
                        anchored_text(
                            p,
                            pos2(body.right() - 5., y + 9.),
                            Align::Max,
                            &age,
                            FontId::proportional(11.),
                            DIM,
                        );
                        let detail = if status.is_empty() {
                            t.detail()
                        } else {
                            status.to_owned()
                        };
                        clipped(
                            p,
                            pos2(x, y + 9.),
                            width - 38.,
                            &detail,
                            FontId::proportional(11.5),
                            ink,
                        );
                        hit.clone().on_hover_text(t.caption());
                    }
                    let mut start = hit.double_clicked();
                    if hit.clicked() || hit.secondary_clicked() {
                        self.selected = Some(id);
                        ui.memory_mut(|m| m.request_focus(search));
                        if hit.clicked() && !start {
                            open = Some((index, id))
                        }
                    }
                    let more = ui
                        .place(
                            Rect::from_center_size(
                                r.right_center() - vec2(12.5, 0.),
                                vec2(25., 28.),
                            ),
                            InkButton::more().frame_when_inactive(false),
                        )
                        .on_hover_text("Thread actions");
                    if selected && studio.capture_target("thread-actions") {
                        Popup::open_id(ui.ctx(), Popup::default_response_id(&more));
                    }
                    let mut actions = |ui: &mut Ui| {
                        ui.set_width(166.);
                        ui.spacing_mut().item_spacing.y = 2.;
                        let row =
                            |ui: &mut Ui, glyph: Icon, name: &str, enabled: bool, danger: bool| {
                                let hit = ui
                                    .add_enabled_ui(enabled, |ui| {
                                        let (r, hit) = ui.allocate_exact_size(
                                            vec2(ui.available_width(), 31.),
                                            Sense::click(),
                                        );
                                        let face = quiet_face(ui.painter(), r, &hit, false);
                                        let ink = if danger { PINK } else { FG };
                                        icon(
                                            ui.painter(),
                                            face.left_center() + vec2(16., 0.),
                                            glyph,
                                            if danger { ink } else { DIM },
                                        );
                                        text(
                                            ui.painter(),
                                            face.left_center() + vec2(34., 0.),
                                            Align2::LEFT_CENTER,
                                            name,
                                            13.,
                                            ink,
                                        );
                                        hit.widget_info(|| {
                                            WidgetInfo::labeled(WidgetType::Button, enabled, name)
                                        });
                                        hit.on_hover_cursor(CursorIcon::PointingHand)
                                    })
                                    .inner;
                                if !enabled {
                                    hit.on_disabled_hover_text("Finish active work first");
                                    return false;
                                }
                                if hit.clicked() {
                                    ui.close();
                                    true
                                } else {
                                    false
                                }
                            };
                        start |= row(ui, Icon::Pen, "Rename", true, false);
                        if row(
                            ui,
                            Icon::Bookmark,
                            if t.favorite() { "Unpin" } else { "Pin" },
                            true,
                            false,
                        ) {
                            apply(ThreadEdit::Pin);
                        }
                        if row(
                            ui,
                            Icon::Archive,
                            if t.archived() { "Unarchive" } else { "Archive" },
                            true,
                            false,
                        ) {
                            apply(ThreadEdit::Archive);
                        }
                        ui.separator();
                        if row(ui, Icon::Trash, "Delete…", t.can_delete(), true) {
                            self.confirm = Some(id);
                        }
                    };
                    let frame = glass_menu(ui);
                    Popup::context_menu(&hit).frame(frame).show(&mut actions);
                    Popup::menu(&more).frame(frame).show(actions);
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
        if let Some(index) = new_thread {
            studio.queue(Action::NewThread(index));
        } else if let Some((index, id, op)) = edit {
            studio.thread_owner_mut(index).edit_thread(id, op);
        } else if let Some((index, id)) = open {
            studio.queue(Action::Thread(index, id));
        }
    }
}
