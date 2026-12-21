//! Draw project tabs and handle switching and renaming.

use super::*;

impl Studio {
    pub(super) fn workspace_keys(&mut self, ctx: &Context) -> bool {
        let n = self.project_count();
        let command = ctx.input(|i| i.modifiers.command);
        let shift = ctx.input(|i| i.modifiers.shift);
        let pressed = |k| ctx.input(|i| i.key_pressed(k));
        if command && pressed(Key::P) {
            self.open_threads();
            return true;
        }
        if command && pressed(Key::K) {
            self.workspace.browser = false;
        }
        if command && pressed(Key::T) {
            self.queue(Action::NewThread(self.project_index()));
            return true;
        }
        if command && pressed(Key::W) {
            self.queue(Action::CloseProject);
            return true;
        }
        if command && shift && pressed(Key::N) {
            self.queue(Action::Fork);
            return true;
        }
        if (command || ctx.input(|i| i.modifiers.ctrl)) && pressed(Key::Tab) {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Key { key: Key::Tab, .. }))
            });
            self.queue(Action::SwitchProject(
                (self.project_index() + if shift { n - 1 } else { 1 }) % n,
            ));
            return true;
        }
        self.workspace.browser
            && self.show_producer
            && !command
            && (ctx.wants_keyboard_input() || pressed(Key::Escape))
    }
    pub(super) fn project_strip(&mut self, ctx: &Context) {
        let n = self.project_count();
        self.advance_tab_menu(ctx);
        let edit_id = Id::new(("project-name", self.workspace.id));
        let editing = ctx.memory(|m| m.has_focus(edit_id));
        let rename = !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::F2));
        let reveal = ctx.data_mut(|d| {
            let last = d.get_temp_mut_or_default::<u64>(Id::new("last-project-tab"));
            let reveal = *last != self.workspace.id;
            *last = self.workspace.id;
            reveal
        });
        TopBottomPanel::top("project-tabs")
            .exact_height(36.)
            .frame(frame(PANEL, 10, 0))
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    history::switcher(ui, self);
                    let width = ui.available_width() - 108.;
                    ui.allocate_ui(vec2(width, 36.), |ui| {
                        ScrollArea::horizontal()
                            .id_salt("tab-scroll")
                            .max_width(width)
                            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.;
                                    let max = (width / n as f32 - 2.).clamp(128., 218.);
                                    let mut action = None;
                                    for i in 0..n {
                                        let (project, a, dirty) = self.project_at(i);
                                        let name = if project.name.trim().is_empty() {
                                            "Untitled"
                                        } else {
                                            project.name.trim()
                                        };
                                        let current = i == self.project_index();
                                        let indicator = a.indicator();
                                        let left = if indicator.is_some() { 25. } else { 13. };
                                        let right = if current { 33. } else { 16. }
                                            + if dirty { 10. } else { 0. };
                                        let mut job = text::LayoutJob::simple_singleline(
                                            name.into(),
                                            bold(13.),
                                            if current { FG } else { DIM },
                                        );
                                        job.wrap = text::TextWrapping::truncate_at_width(
                                            max - left - right,
                                        );
                                        let g = ui.painter().layout_job(job);
                                        let size = vec2(
                                            if current && editing {
                                                max
                                            } else {
                                                (g.size().x + left + right).clamp(112., max)
                                            },
                                            34.,
                                        );
                                        let (rect, _) =
                                            ui.allocate_exact_size(size, Sense::hover());
                                        let body = Rect::from_min_max(
                                            rect.min,
                                            rect.max - vec2(if current { 29. } else { 0. }, 0.),
                                        );
                                        let id = ui.id().with(i);
                                        let pick = ui.interact(
                                            body,
                                            id,
                                            if current && editing {
                                                Sense::hover()
                                            } else {
                                                Sense::click()
                                            },
                                        );
                                        let begin = current && (pick.double_clicked() || rename);
                                        if !current && pick.clicked() {
                                            action = Some(Action::SwitchProject(i));
                                        }
                                        if current && reveal {
                                            pick.scroll_to_me(None);
                                        }
                                        let p = ui.painter();
                                        if current || pick.hovered() || pick.has_focus() {
                                            p.rect_filled(
                                                rect,
                                                CornerRadius {
                                                    nw: 5,
                                                    ne: 5,
                                                    sw: 0,
                                                    se: 0,
                                                },
                                                if current {
                                                    RAISED
                                                } else {
                                                    RAISED.gamma_multiply(0.58)
                                                },
                                            );
                                        }
                                        if current {
                                            p.rect_filled(
                                                Rect::from_min_size(
                                                    rect.left_bottom() - vec2(0., 2.),
                                                    vec2(rect.width(), 2.),
                                                ),
                                                0.,
                                                ACCENT,
                                            );
                                        }
                                        if let Some(col) = indicator {
                                            p.circle_filled(
                                                rect.left_center() + vec2(12., 0.),
                                                3.5,
                                                col,
                                            );
                                        }
                                        let pos = rect.left_center() + vec2(left, 0.);
                                        let origin = ink_origin(&g, pos, Align::Min);
                                        if dirty {
                                            p.circle_filled(
                                                pos + vec2(g.size().x + 7., 0.),
                                                2.5,
                                                AMBER,
                                            );
                                        }
                                        if !current || (!editing && !begin) {
                                            p.galley(origin, g, if current { FG } else { DIM });
                                        }
                                        pick.widget_info(|| {
                                            WidgetInfo::labeled(WidgetType::Button, true, name)
                                        });
                                        self.tab_menu(&pick, i);
                                        pick.on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "{name} · {} threads{} · Double-click to rename",
                                                a.all().count(),
                                                if dirty { " · Unsaved" } else { "" }
                                            ));
                                        if current {
                                            if editing || begin {
                                                let edit = ui.put(
                                                    body.shrink2(vec2(6., 3.)),
                                                    TextEdit::singleline(&mut self.project.name)
                                                        .id(edit_id)
                                                        .char_limit(60)
                                                        .frame(false)
                                                        .font(bold(13.))
                                                        .text_color(FG)
                                                        .hint_text("Untitled"),
                                                );
                                                if begin {
                                                    edit.request_focus();
                                                    if let Some(mut state) =
                                                        TextEdit::load_state(ctx, edit_id)
                                                    {
                                                        state.cursor.set_char_range(Some(
                                                            text::CCursorRange::two(
                                                                text::CCursor::new(0),
                                                                text::CCursor::new(
                                                                    self.project
                                                                        .name
                                                                        .chars()
                                                                        .count(),
                                                                ),
                                                            ),
                                                        ));
                                                        state.store(ctx, edit_id);
                                                    }
                                                }
                                            }
                                            let p = ui.painter();
                                            let r = Rect::from_center_size(
                                                rect.right_center() - vec2(15., 0.),
                                                Vec2::splat(22.),
                                            );
                                            let hit =
                                                ui.interact(r, id.with("close"), Sense::click());
                                            let face = quiet_face(p, r, &hit, false);
                                            icon(
                                                p,
                                                face.center(),
                                                Icon::Close,
                                                if hit.hovered() { FG } else { DIM },
                                            );
                                            hit.widget_info(|| {
                                                WidgetInfo::labeled(
                                                    WidgetType::Button,
                                                    true,
                                                    "Close project",
                                                )
                                            });
                                            if hit
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .on_hover_text(shortcut!("Close project · ", "W"))
                                                .clicked()
                                            {
                                                action = Some(Action::CloseProject);
                                            }
                                        }
                                    }
                                    if let Some(a) = action {
                                        self.queue(a);
                                    }
                                });
                            });
                    });
                    if tool(ui, Icon::Plus, shortcut!("New project · ", "N")).clicked() {
                        self.queue(Action::New);
                    }
                    if tool(ui, Icon::Folder, shortcut!("Open projects · ", "Shift+O")).clicked() {
                        self.projects.open = true;
                    }
                    if tool(ui, Icon::History, shortcut!("All project threads · ", "P")).clicked()
                    {
                        self.open_threads();
                    }
                });
            });
    }
}
