//! Draw project tabs and handle switching and renaming.

use super::*;
use shortcuts::Command;

impl Studio {
    pub(super) fn project_strip(&mut self, ctx: &Context) {
        let n = self.project_count();
        self.advance_tab_menu(ctx);
        let edit_id = Id::new(("project-name", self.workspace.id));
        let editing = ctx.memory(|m| m.has_focus(edit_id));
        let rename = ctx
            .data_mut(|d| d.remove_temp::<bool>(Id::new("rename song")))
            .is_some();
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
                                    let mut tabs=Vec::with_capacity(n);
                                    let mut moving=None;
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
                                            match self.project_version(i) {
                                                "Main" | "" => name.into(),
                                                version => format!("{name} · {version}"),
                                            },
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
                                                Sense::click_and_drag()
                                            },
                                        );
                                        tabs.push(rect);
                                        if n>1 && (pick.dragged() || pick.drag_stopped()) {
                                            moving=Some((i,pick.drag_stopped()));
                                        }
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
                                                "{name} · {} threads{} · Drag to reorder · Double-click to rename",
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
                                                .on_hover_text(Command::Close.tip("Close project", &self.producer))
                                                .clicked()
                                            {
                                                action = Some(Action::CloseProject);
                                            }
                                        }
                                    }
                                    if let Some((from,drop))=moving
                                        && let Some(pos)=ui.input(|i|i.pointer.interact_pos()){
                                        let clip=ui.clip_rect();
                                        let slot=tabs.partition_point(|r|r.center().x<pos.x);
                                        let to=slot-usize::from(slot>from);
                                        if drop {
                                            if clip.expand2(vec2(12.,24.)).contains(pos){
                                                self.move_tab(from,to);
                                                ctx.request_repaint();
                                            }
                                        }else{
                                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                                            let x=tabs.get(slot).map_or(tabs[n-1].right(),Rect::left);
                                            let r=tabs[from];
                                            ui.painter().rect_filled(r,5.,VIOLET.gamma_multiply(0.2));
                                            ui.painter().vline(x.clamp(clip.left()+1.,clip.right()-1.),r.y_range(),Stroke::new(2_f32,MINT));
                                            let speed=(clip.left()+26.-pos.x).max(0.)-(pos.x-clip.right()+26.).max(0.);
                                            if speed!=0. {
                                                ui.scroll_with_delta(vec2(speed.clamp(-14.,14.),0.));
                                                ctx.request_repaint();
                                            }
                                        }
                                    }else if let Some(a) = action {
                                        self.queue(a);
                                    }
                                });
                            });
                    });
                    if tool(ui, Icon::Plus, &Command::New.tip("New project", &self.producer)).clicked() {
                        self.queue(Action::New);
                    }
                    if tool(ui, Icon::Folder, &Command::Projects.tip("Open projects", &self.producer)).clicked() {
                        self.projects.open = true;
                    }
                    if tool(ui, Icon::Threads, &Command::Threads.tip("All project threads", &self.producer)).clicked()
                    {
                        self.open_threads();
                    }
                });
            });
    }
}
