//! Every project's Producer threads, shown in the Producer panel.
use super::*;
use shortcuts::Command;
mod sidebar;
pub(super) use sidebar::Sidebar;

fn heading(ui: &mut Ui) -> bool {
    let (r, hit) = ui.allocate_exact_size(vec2(97., 30.), Sense::click());
    let p = ui.painter();
    let face = quiet_face(p, r, &hit, false);
    let c = face.left_center() + vec2(11., 0.);
    icon(p, c, Icon::Back, DIM);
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

impl Studio {
    pub(crate) fn thread_browser(&mut self, ui: &mut Ui) -> bool {
        if !self.workspace.browser {
            return false;
        }
        let mut back = false;
        ui.horizontal(|ui| {
            back = heading(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(
                    ui,
                    Icon::Plus,
                    &Command::New.tip("New project", &self.producer),
                )
                .clicked()
                {
                    self.queue(Action::New);
                }
                if ui
                    .add(
                        InkButton::new(title("Projects…", 13.).color(DIM))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(Command::Projects.tip("Open a project", &self.producer))
                    .clicked()
                {
                    self.projects.open = true;
                    back = true;
                }
            });
        });
        self.thread_list(ui);
        // The list takes Escape first, to clear a search or leave a name as it was.
        back |= !Popup::is_any_open(ui.ctx())
            && !self.projects.open
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if back {
            self.workspace.browser = false;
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
    s.workspace.sidebar.filter = 1;
    render(&mut s, vec![]);
    render(&mut s, vec![Event::Text("NIGHT".into())]);
    assert_eq!(s.workspace.sidebar.query, "NIGHT");
    render(&mut s, vec![press(Key::Enter)]);
    assert!(matches!(s.action, Some(Action::Thread(0, target)) if target == id));
    assert_eq!(
        s.project_index(),
        active,
        "Switch only when dispatching the action"
    );
}
