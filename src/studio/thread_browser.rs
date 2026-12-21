//! A single, searchable view of the Producer threads in all open songs.
use super::*;
mod sidebar;
pub(super) use sidebar::Sidebar;

fn heading(ui: &mut Ui) -> bool {
    let (r, hit) = ui.allocate_exact_size(vec2(97., 30.), Sense::click());
    let p = ui.painter();
    let face = quiet_face(p, r, &hit, false);
    let c = face.left_center() + vec2(11., 0.);
    p.add(Shape::line(
        vec![c + vec2(2.5, -5.), c - vec2(2.5, 0.), c + vec2(2.5, 5.)],
        Stroke::new(1.7_f32, DIM),
    ));
    anchored_text(
        p,
        face.left_center() + vec2(26., 0.),
        Align::Min,
        "Threads",
        bold(16.),
        FG,
    );
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Back to Producer"));
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Back to Producer · Esc")
        .clicked()
}

pub(super) fn search(ui: &mut Ui, value: &mut String, focus: bool, hint: &str) -> (bool, bool) {
    let id = ui.id().with("thread search");
    let submit = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::hover());
    ui.painter().rect_filled(r, 7., field_fill(ui));
    search_icon(ui.painter(), r);
    let field = Rect::from_min_max(r.min + vec2(30., 0.), r.max - vec2(30., 0.));
    let font = FontId::proportional(13.);
    let hint = if ui
        .painter()
        .layout_no_wrap(hint.into(), font.clone(), DIM)
        .size()
        .x
        > field.width() - 4.
    {
        "Search threads"
    } else {
        hint
    };
    let response = ui.put(
        field,
        TextEdit::singleline(value)
            .id(id)
            .min_size(field.size())
            .vertical_align(Align::Center)
            // Balance the extra leading above the text baseline.
            .margin(Margin {
                bottom: 4,
                ..Margin::ZERO
            })
            .frame(false)
            .font(font)
            .text_color(FG)
            .char_limit(120)
            .hint_text(RichText::new(hint).color(DIM)),
    );
    let clear = !value.is_empty()
        && icon_button(
            ui,
            r.right_center() - vec2(15., 0.),
            id.with("clear"),
            Icon::Close,
            DIM,
            "Clear search",
        );
    if clear {
        value.clear();
    }
    if focus || clear || (submit && response.lost_focus()) {
        response.request_focus();
    }
    field_surface(ui.painter(), r, &response);
    (submit, clear || response.changed())
}

fn icon_button(ui: &Ui, center: Pos2, id: Id, glyph: Icon, ink: Color32, hint: &str) -> bool {
    let r = Rect::from_center_size(center, Vec2::splat(28.));
    let hit = ui.interact(r, id, Sense::click());
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    if ui.is_rect_visible(r) {
        let face = quiet_face(ui.painter(), r, &hit, false);
        icon(
            ui.painter(),
            face.center(),
            glyph,
            if hit.hovered() { FG } else { ink },
        );
    }
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
}

pub(super) fn clipped(
    p: &Painter,
    at: Pos2,
    width: f32,
    value: &str,
    font: FontId,
    ink: Color32,
) -> f32 {
    let mut job = text::LayoutJob::simple_singleline(value.into(), font, ink);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
    let g = p.layout_job(job);
    let used = g.mesh_bounds.width().clamp(0., width.max(0.));
    p.galley(ink_origin(&g, at, Align::Min), g, ink);
    used
}

fn project_header(ui: &mut Ui, index: usize, project: &Project, dirty: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let name = ui.interact(
        Rect::from_min_max(r.min, r.max - vec2(31., 0.)),
        ui.id().with(("song title", index)),
        Sense::hover(),
    );
    let p = ui.painter();
    icon(
        p,
        r.left_center() + vec2(13., 0.),
        Icon::Music,
        color(index),
    );
    let at = r.left_center() + vec2(30., 0.);
    let title = if project.name.trim().is_empty() {
        "Untitled"
    } else {
        &project.name
    };
    let used = clipped(p, at, r.width() - 78., title, bold(14.), FG);
    if dirty {
        p.circle_filled(at + vec2(9. + used, 0.), 2.6, AMBER);
    }
    name.on_hover_text(if dirty {
        format!("{title} · Unsaved changes")
    } else {
        title.into()
    });
    icon_button(
        ui,
        r.right_center() - vec2(15., 0.),
        ui.id().with(("new thread", index)),
        Icon::NewChat,
        DIM,
        "New thread in this project",
    )
}

fn thread_row(ui: &mut Ui, index: usize, thread: &Producer, selected: bool) -> Option<Action> {
    let id = ui.id().with(("thread", index, thread.id()));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
    let mut open = r;
    if thread.is_running() {
        // Keep Stop a separate hit target, including for keyboard navigation.
        open.max.x -= 31.;
    }
    let hit = ui.interact(open, id, Sense::click());
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    let caption = thread.caption().trim();
    hit.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, caption));
    let clicked = hit.clicked();
    if ui.is_rect_visible(r) {
        let p = ui.painter();
        let face = quiet_face(p, r, &hit, selected);
        let left = r.left() + 30.;
        let right = open.right() - 9.;
        let y = face.center().y;
        if thread.favorite() {
            icon(p, pos2(r.left() + 13., y), Icon::Bookmark, AMBER);
        } else if selected {
            p.circle_filled(pos2(r.left() + 13., y), 3., ACCENT);
        }
        let first_line = caption.lines().next().unwrap_or_default();
        clipped(
            p,
            pos2(left, y - 8.5),
            right - left,
            first_line,
            bold(13.5),
            FG,
        );
        let mut detail_right = right;
        if let Some((state, ink)) = thread.tag() {
            let g = p.layout_no_wrap(state.into(), bold(11.5), ink);
            let origin = ink_origin(&g, pos2(right, y + 9.), Align::Max);
            detail_right -= g.mesh_bounds.width() + 10.;
            p.galley(origin, g, ink);
        }
        let detail = thread.detail();
        clipped(
            p,
            pos2(left, y + 9.),
            detail_right - left,
            &detail,
            FontId::proportional(12.),
            DIM,
        );
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.set_max_width(310.);
                ui.label(caption.chars().take(240).collect::<String>());
                label(ui, &detail);
            });
    }
    if thread.is_running()
        && icon_button(
            ui,
            r.right_center() - vec2(15., 0.),
            id.with("stop"),
            Icon::Stop,
            PINK,
            "Stop this thread",
        )
    {
        return Some(Action::StopThread(index, thread.id()));
    }
    clicked.then_some(Action::Thread(index, thread.id()))
}

impl Studio {
    pub(crate) fn thread_browser(&mut self, ui: &mut Ui) -> bool {
        if !self.workspace.browser {
            return false;
        }
        let mut action = None;
        let mut back = !Popup::is_any_open(ui.ctx())
            && !self.projects.open
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        ui.horizontal(|ui| {
            back |= heading(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Plus, shortcut!("New project · ", "N")).clicked() {
                    action = Some(Action::New);
                }
                if ui
                    .add(
                        InkButton::new(title("Projects…", 13.).color(DIM))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(shortcut!("Open a project · ", "Shift+O"))
                    .clicked()
                {
                    self.projects.open = true;
                    back = true;
                }
            });
        });
        let (submit, mut reset) = search(
            ui,
            &mut self.workspace.search,
            std::mem::take(&mut self.workspace.focus_search),
            "Find a song, thread or message",
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (i, name) in ["All", "Working", "Attention", "Archived"]
                .into_iter()
                .enumerate()
            {
                if tab(ui, name, self.workspace.filter == i).clicked() {
                    self.workspace.filter = i;
                    reset = true;
                }
            }
        });
        ui.separator();
        let query = self.workspace.search.trim().to_lowercase();
        let mut first = None;
        let mut list = ScrollArea::vertical()
            .id_salt("project threads")
            .auto_shrink([false, false]);
        if reset {
            list = list.vertical_scroll_offset(0.);
        }
        list.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.set_width(ui.available_width() - 8.);
            for index in 0..self.project_count() {
                let (project, active, dirty) = self.project_at(index);
                let by_project = query.is_empty() || project.name.to_lowercase().contains(&query);
                let mut threads = [true, false]
                    .into_iter()
                    .flat_map(|star| active.all().filter(move |t| t.favorite() == star))
                    .filter(|t| match self.workspace.filter {
                        3 => t.archived(),
                        _ if t.archived() => false,
                        1 => t.is_running(),
                        2 => t.needs_attention(),
                        _ => true,
                    })
                    .filter(|t| by_project || t.matches_query(&query))
                    .peekable();
                if threads.peek().is_none() {
                    continue;
                }
                if first.is_some() {
                    ui.add_space(10.);
                }
                if project_header(ui, index, project, dirty) {
                    action = Some(Action::NewThread(index));
                }
                for t in threads {
                    first.get_or_insert(Action::Thread(index, t.id()));
                    let selected = index == self.project_index() && t.id() == active.id();
                    if let Some(next) = thread_row(ui, index, t, selected) {
                        action = Some(next);
                    }
                }
            }
            if first.is_none() {
                ui.add_space(12.);
                label(
                    ui,
                    if !query.is_empty() {
                        "No matching threads"
                    } else if self.workspace.filter == 1 {
                        "No threads are running."
                    } else {
                        "Everything is caught up."
                    },
                );
                ui.add_space(6.);
                if ui.ink_button("Show all threads").clicked() {
                    self.workspace.filter = 0;
                    self.workspace.search.clear();
                    self.workspace.focus_search = true;
                }
            }
        });
        if back {
            self.workspace.browser = false;
        } else if let Some(next) = action.or(if submit { first } else { None }) {
            if !matches!(next, Action::StopThread(..)) {
                self.workspace.browser = false;
            }
            self.queue(next);
        }
        true
    }
}

#[test]
fn search_opens_a_thread_in_another_project_and_escape_leaves_it_running() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    s.project.name = "Midnight".into();
    s.producer.example_busy();
    let id = s.producer.id();
    s.workspace_action(Action::New);
    let active = s.project_index();
    assert_ne!(active, 0);
    let render = |s: &mut Studio, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(258., 580.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                s.thread_browser(ui);
            });
        });
    };
    let press = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    s.open_threads();
    render(&mut s, vec![]);
    render(&mut s, vec![press(Key::Escape)]);
    assert!(!s.workspace.browser);
    assert!(s.action.is_none() && s.project_at(0).1.is_running());
    s.open_threads();
    s.workspace.filter = 1;
    render(&mut s, vec![]);
    render(&mut s, vec![Event::Text("NIGHT".into())]);
    assert_eq!(s.workspace.search, "NIGHT");
    render(&mut s, vec![press(Key::Enter)]);
    assert!(matches!(s.action, Some(Action::Thread(0, target)) if target == id));
    assert_eq!(
        s.project_index(),
        active,
        "Switch only when dispatching the action"
    );
}
