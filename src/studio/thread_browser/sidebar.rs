//! One list of threads for every project, open or closed. The Producer panel and the
//! column beside it both show it.

use super::*;
use crate::panel::{Brief, ThreadEdit};
use crate::studio::closed_threads::Want;
use shortcuts::Command;
use std::collections::{HashMap, HashSet};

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

/// Threads a project shows before "Show more".
const FEW: usize = 6;

#[derive(Default)]
pub(in crate::studio) struct Sidebar {
    open: bool,
    pub(in crate::studio) focus: bool,
    /// All, Working, Attention or Archived.
    pub(in crate::studio) filter: usize,
    pub(in crate::studio) query: String,
    needle: String,
    selected: Option<u64>,
    rename: Option<(u64, String)>,
    confirm: Option<u64>,
    matches: HashMap<u64, (usize, u64, bool)>,
    /// Projects somebody folded or unfolded. The rest follow whether they are open.
    folded: HashMap<u64, bool>,
    expanded: HashSet<u64>,
}

/// A thread in an open song, or the summary of one in a closed project.
#[derive(Clone, Copy)]
enum Item<'a> {
    Open(usize, &'a Producer),
    Closed(&'a Path, &'a Brief),
}

struct Group<'a> {
    id: u64,
    name: &'a str,
    /// What tells it from another project of the same name.
    place: Option<String>,
    dirty: bool,
    source: Source<'a>,
    /// How many threads work or wait for an answer.
    working: usize,
    waiting: usize,
    folded: bool,
    hidden: usize,
    rows: Vec<(u64, Item<'a>)>,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Tab(usize),
    File(&'a Path),
}

/// Ids of tabs and threads are small counters, so the top bit keeps files apart.
fn file_id(value: impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(value) | 1 << 63
}

impl Item<'_> {
    fn title(&self) -> &str {
        let text = match self {
            Item::Open(_, t) => t.caption(),
            Item::Closed(_, b) => &b.title,
        };
        text.trim().lines().next().unwrap_or_default()
    }
    fn status(&self) -> Option<(&'static str, Status)> {
        match self {
            Item::Open(_, t) => t.tag(),
            Item::Closed(_, b) if b.stopped => Some(("Stopped", Status::Stopped)),
            Item::Closed(_, b) if b.unread => Some(("Done", Status::Done)),
            Item::Closed(..) => None,
        }
    }
    fn detail(&self) -> String {
        match self {
            Item::Open(_, t) => t.detail(),
            Item::Closed(_, b) => b.detail.clone(),
        }
    }
    fn favorite(&self) -> bool {
        match self {
            Item::Open(_, t) => t.favorite(),
            Item::Closed(_, b) => b.starred,
        }
    }
    fn age(&self) -> String {
        match self {
            Item::Open(_, t) => t.relative_time(),
            Item::Closed(_, b) => b.age(),
        }
    }
    fn updated(&self) -> u64 {
        match self {
            Item::Open(_, t) => t.updated(),
            Item::Closed(_, b) => b.updated,
        }
    }
}

/// The centers of the menu and of Stop, from the right end of a row. The time
/// ends where Stop does, and a thread that works shows Stop in its place.
const MENU: f32 = 14.;
const STOP: f32 = 38.;
const TIME: f32 = 31.;

/// Click the name to fold the project. Returns whether it was, and which button.
fn project_header(ui: &mut Ui, g: &Group) -> (bool, Option<bool>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let closed = matches!(g.source, Source::File(_));
    let buttons = if closed { 58. } else { 31. };
    let name = Rect::from_min_max(r.min, r.max - vec2(buttons, 0.));
    let hit = ui.interact(name, ui.id().with(("project", g.id)), Sense::click());
    let title = if g.name.trim().is_empty() {
        "Untitled"
    } else {
        g.name
    };
    let p = ui.painter();
    let face = quiet_face(p, name, &hit, false);
    let c = face.left_center() + vec2(13., 0.);
    let arm = if g.folded {
        [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
    } else {
        [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
    };
    p.add(Shape::line(
        arm.map(|v| c + v).to_vec(),
        Stroke::new(1.9_f32, DIM),
    ));
    let mut right = name.right() - 6.;
    for (n, state) in [(g.waiting, Status::Asks), (g.working, Status::Works)] {
        if n > 0 {
            let ink = state.ink();
            let text = p.layout_no_wrap(n.to_string(), bold(11.5), ink);
            let width = text.mesh_bounds.width();
            p.galley(ink_origin(&text, pos2(right, c.y), Align::Max), text, ink);
            state.paint(p, pos2(right - width - 10., c.y));
            right -= width + 22.;
        }
    }
    let at = face.left_center() + vec2(28., 0.);
    let ink = if closed { ACCENT } else { FG };
    let mut used = clipped(p, at, right - at.x - 12., title, bold(14.), ink);
    if let Some(place) = &g.place {
        let next = at + vec2(used + 8., 0.);
        let room = right - next.x - 12.;
        if room > 24. {
            used += 8. + clipped(p, next, room, place, FontId::proportional(12.), DIM);
        }
    }
    if g.dirty {
        p.circle_filled(at + vec2(9. + used, 0.), 2.6, AMBER);
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::CollapsingHeader, true, !g.folded, title));
    let mut hint = match g.source {
        Source::File(path) => format!("{title} · Closed\n{}", path.display()),
        Source::Tab(_) if g.dirty => format!("{title} · Unsaved changes"),
        Source::Tab(_) => title.to_owned(),
    };
    for (n, what) in [(g.working, "working"), (g.waiting, "waiting for you")] {
        if n > 0 {
            hint += &format!("\n{n} {what}");
        }
    }
    let toggled = hit
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked();
    let button = |x: f32, name: &str, glyph, hint: &str| {
        icon_button(
            ui,
            r.right_center() - vec2(x, 0.),
            ui.id().with((name, g.id)),
            glyph,
            DIM,
            hint,
        )
    };
    let mut action = None;
    if button(
        MENU,
        "new thread",
        Icon::NewChat,
        "New thread in this project",
    ) {
        action = Some(true);
    }
    if closed
        && button(
            MENU + 28.,
            "open project",
            Icon::Folder,
            "Open this project",
        )
    {
        action = Some(false);
    }
    (toggled, action)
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
        SidePanel::new(side, "producer thread column")
            .default_width(292.)
            .width_range(216.0..=(ctx.screen_rect().width() * 0.32).clamp(216., 420.))
            .resizable(true)
            .frame(frame(PANEL, 9, 12))
            .show(ctx, |ui| {
                console_panel(ui, vec2(9., 12.), PANEL);
                ui.horizontal(|ui| {
                    ui.label(title("Threads", 15.).color(FG));
                    trailing(ui, |ui| {
                        if tool(ui, Icon::Close, "Hide thread column").clicked() {
                            self.workspace.sidebar.open = false
                        }
                        if tool(
                            ui,
                            Icon::Folder,
                            &Command::Projects.tip("Projects", &self.producer),
                        )
                        .clicked()
                        {
                            self.projects.open = true;
                        }
                    });
                });
                self.thread_list(ui);
            });
    }

    pub(super) fn thread_list(&mut self, ui: &mut Ui) {
        self.refresh_closed_threads(ui.ctx());
        let mut s = std::mem::take(&mut self.workspace.sidebar);
        s.show(self, ui);
        self.workspace.sidebar = s;
    }
}

impl Sidebar {
    /// Shows every thread of one project instead of the newest few.
    pub(in crate::studio) fn show_all(&mut self, project: u64) {
        self.expanded.insert(project);
    }
    fn admits(&self, item: Item) -> bool {
        let archived = match item {
            Item::Open(_, t) => t.archived(),
            Item::Closed(_, b) => b.archived,
        };
        match (self.filter, item) {
            (3, _) => archived,
            _ if archived => false,
            (1, Item::Open(_, t)) => t.is_running(),
            (2, Item::Open(_, t)) => t.needs_attention(),
            (1, _) => false,
            (2, Item::Closed(_, b)) => b.unread || b.stopped,
            _ => true,
        }
    }
    fn found(&mut self, id: u64, item: Item, input: bool) -> bool {
        let needle = &self.needle;
        match item {
            // Replies may arrive without input. Drafts and titles only
            // need to be checked after UI events.
            Item::Open(_, t) => {
                let turns = t.turn_count();
                let hit = self
                    .matches
                    .entry(id)
                    .or_insert_with(|| (turns, t.stamp(), t.matches_query(needle)));
                if hit.0 != turns || (input && hit.1 != t.stamp()) {
                    *hit = (turns, t.stamp(), t.matches_query(needle));
                }
                hit.2
            }
            Item::Closed(_, b) => {
                self.matches
                    .entry(id)
                    .or_insert_with(|| (0, 0, b.matches(needle)))
                    .2
            }
        }
    }
    fn groups<'a>(&mut self, studio: &'a Studio, input: bool) -> Vec<Group<'a>> {
        let current = studio.producer.id();
        let narrowed = self.filter != 0 || !self.needle.is_empty();
        let mut groups = Vec::new();
        let mut add = |list: &mut Self, mut g: Group<'a>, items: Vec<(u64, Item<'a>)>| {
            let named = list.needle.is_empty() || g.name.to_lowercase().contains(&list.needle);
            for (id, item) in items {
                if let Item::Open(_, t) = item {
                    g.working += usize::from(t.is_running());
                    g.waiting += usize::from(t.waits());
                }
                if list.admits(item) && (named || list.found(id, item, input)) {
                    g.rows.push((id, item));
                }
            }
            if narrowed && g.rows.is_empty() {
                return;
            }
            // Newest first. Choosing a thread does not move its row away from the pointer.
            g.rows
                .sort_by_key(|(id, t)| (!t.favorite(), std::cmp::Reverse(t.updated()), *id));
            let closed = matches!(g.source, Source::File(_));
            g.folded = !narrowed && *list.folded.get(&g.id).unwrap_or(&closed);
            if g.folded {
                g.rows.clear();
            } else if !narrowed && !list.expanded.contains(&g.id) && g.rows.len() > FEW + 1 {
                let all = g.rows.len();
                let mut n = 0;
                g.rows.retain(|(id, _)| {
                    n += 1;
                    n <= FEW || *id == current
                });
                g.hidden = all - g.rows.len();
            }
            groups.push(g);
        };
        let recent = &studio.projects.recent;
        let mut names: Vec<(String, Option<&Path>)> = (0..studio.project_count())
            .map(|i| {
                let name = studio.project_at(i).0.name.trim().to_owned();
                (name, studio.tab_info(i).1)
            })
            .collect();
        let tabs = names.len();
        for c in &studio.workspace.closed.list {
            names.push((recent.name(&c.path).to_owned(), Some(&c.path)));
        }
        let mut places = super::super::workspace::labels::places(&names, |p| recent.edited(p));
        let group = |id, name, place, dirty, source| Group {
            id,
            name,
            place,
            dirty,
            source,
            working: 0,
            waiting: 0,
            folded: false,
            hidden: 0,
            rows: vec![],
        };
        for (index, place) in places[..tabs].iter_mut().enumerate() {
            let (project, owner, dirty) = studio.project_at(index);
            let items = owner
                .all()
                .map(|t| (t.id(), Item::Open(index, t)))
                .collect();
            let id = studio.tab_id(index);
            add(
                self,
                group(id, &project.name, place.take(), dirty, Source::Tab(index)),
                items,
            );
        }
        for (n, c) in studio.workspace.closed.list.iter().enumerate() {
            let place = places[tabs + n].take();
            let items = c.threads.iter().enumerate().map(|(n, b)| {
                (
                    file_id((&c.path, n, b.updated)),
                    Item::Closed(c.path.as_path(), b),
                )
            });
            let items = items.collect();
            add(
                self,
                group(
                    file_id(&c.path),
                    recent.name(&c.path),
                    place,
                    false,
                    Source::File(&c.path),
                ),
                items,
            );
        }
        groups
    }
    fn show(&mut self, studio: &mut Studio, ui: &mut Ui) {
        let search = ui.id().with("thread search");
        // egui releases text focus on Escape before laying out this frame.
        let focused = ui.memory(|m| m.has_focus(search) || m.had_focus_last_frame(search));
        let key = |k| ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let navigating = focused && self.rename.is_none() && !Popup::is_any_open(ui.ctx());
        let down = navigating && key(Key::ArrowDown);
        let up = navigating && key(Key::ArrowUp);
        let enter = navigating && key(Key::Enter);
        let rename = navigating && studio.pressed(ui.ctx(), Command::Rename);
        // With nothing to clear, Escape belongs to whoever shows the list.
        let clear =
            navigating && (!self.query.is_empty() || self.confirm.is_some()) && key(Key::Escape);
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
            for (i, name) in ["All", "Working", "Attention", "Archived"]
                .into_iter()
                .enumerate()
            {
                if tab(ui, name, self.filter == i).clicked() {
                    self.filter = i;
                    reset = true;
                    ui.memory_mut(|m| m.request_focus(search));
                }
            }
        });
        if reset {
            self.matches.clear();
            self.selected = None;
            self.confirm = None;
            self.rename = None;
        }
        let needle = self.query.trim().to_lowercase();
        if needle != self.needle {
            self.needle = needle;
            self.matches.clear();
        }
        ui.separator();
        let input = ui.input(|i| !i.events.is_empty());
        let groups = self.groups(studio, input);
        if groups.is_empty() {
            ui.add_space(6.);
            label(
                ui,
                if !self.needle.is_empty() {
                    "No matching threads"
                } else {
                    [
                        "",
                        "No threads are running.",
                        "Everything is caught up.",
                        "No archived threads.",
                    ][self.filter]
                },
            );
            ui.add_space(4.);
            if ui.ink_button("Show all threads").clicked() {
                self.filter = 0;
                self.query.clear();
                self.focus = true;
            }
            return;
        }
        let flat: Vec<_> = groups.iter().flat_map(|g| &g.rows).copied().collect();
        let mut picked = None;
        if let Some(last) = flat.len().checked_sub(1) {
            let target = self.selected.unwrap_or(studio.producer.id());
            let found = flat.iter().position(|r| r.0 == target);
            let mut pos = found.unwrap_or(0);
            if up {
                pos = pos.saturating_sub(1)
            }
            if down {
                pos = (pos + 1).min(last)
            }
            let (id, current) = flat[pos];
            // A folded project keeps its current thread out of sight, not another one selected.
            if found.is_some() || up || down || !self.needle.is_empty() {
                self.selected = Some(id);
                if enter {
                    picked = Some(current);
                }
                if rename && matches!(current, Item::Open(..)) {
                    self.rename = Some((id, current.title().into()));
                }
            }
        }
        let mut open = picked;
        let mut project = None;
        let mut stop = None;
        let mut edit = None;
        let mut fold = None;
        let area = ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false]);
        list(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            for (n, g) in groups.iter().enumerate() {
                if n > 0 {
                    ui.add_space(if g.folded { 1. } else { 7. });
                }
                let (toggled, action) = project_header(ui, g);
                if toggled {
                    fold = Some((g.id, !g.folded));
                }
                if let Some(new) = action {
                    project = Some((g.source, new));
                }
                for &(id, item) in &g.rows {
                    let selected = self.selected == Some(id);
                    let t = item;
                    let index = match item {
                        Item::Open(index, _) => index,
                        Item::Closed(..) => usize::MAX,
                    };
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
                    // Stop and the menu stay separate targets, also for the keyboard.
                    let running = matches!(item, Item::Open(_, t) if t.is_running());
                    body.max.x -= match item {
                        Item::Open(..) if running => STOP + 14.,
                        Item::Open(..) => 2. * MENU,
                        Item::Closed(..) => 0.,
                    };
                    let hit = ui.interact(body, ui.id().with(id), Sense::click());
                    if selected && (up || down || reset) {
                        hit.scroll_to_me(None)
                    }
                    if ui.is_rect_visible(r) {
                        let p = ui.painter();
                        let face = quiet_face(p, r, &hit, selected);
                        let state = t.status();
                        let status = state.map_or("", |s| s.0);
                        let ink = state.map_or(DIM, |s| s.1.ink());
                        let x = r.left() + 28.;
                        let y = face.center().y;
                        let width = r.right() - if running { STOP + 14. } else { TIME } - x;
                        if t.favorite() {
                            icon(p, pos2(r.left() + 13., y), Icon::Bookmark, AMBER);
                        } else if let Some((_, state)) = state {
                            state.paint(p, pos2(r.left() + 13., y));
                        }
                        clipped(
                            p,
                            pos2(x, y - 9.),
                            width,
                            t.title(),
                            bold(13.),
                            if selected { FG } else { ACCENT },
                        );
                        // A thread that works has Stop there instead.
                        let age = if running { String::new() } else { t.age() };
                        let time = p.layout_no_wrap(age, FontId::proportional(11.), DIM);
                        let taken = time.size().x + 8.;
                        let at = pos2(r.right() - TIME, y + 9.);
                        p.galley(ink_origin(&time, at, Align::Max), time, DIM);
                        let detail = if status.is_empty() {
                            t.detail()
                        } else {
                            status.to_owned()
                        };
                        clipped(
                            p,
                            pos2(x, y + 9.),
                            width - taken,
                            &detail,
                            FontId::proportional(11.5),
                            ink,
                        );
                        hit.clone()
                            .on_hover_text(format!("{}\n{}", t.title(), t.detail()));
                    }
                    hit.widget_info(|| {
                        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, t.title())
                    });
                    let mut start = hit.double_clicked();
                    if hit.clicked() || hit.secondary_clicked() {
                        self.selected = Some(id);
                        ui.memory_mut(|m| m.request_focus(search));
                        if hit.clicked() && !start {
                            open = Some(item)
                        }
                    }
                    if running
                        && icon_button(
                            ui,
                            r.right_center() - vec2(STOP, 0.),
                            hit.id.with("stop"),
                            Icon::Stop,
                            PINK,
                            "Stop this thread",
                        )
                    {
                        stop = Some((index, id));
                    }
                    let Item::Open(_, t) = item else { continue };
                    let more = ui
                        .place(
                            Rect::from_center_size(
                                r.right_center() - vec2(MENU, 0.),
                                vec2(28., 28.),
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
                if g.hidden > 0
                    && ui
                        .add(
                            InkButton::new(
                                title(format!("Show {} more", g.hidden), 12.).color(DIM),
                            )
                            .frame_when_inactive(false),
                        )
                        .clicked()
                {
                    self.expanded.insert(g.id);
                }
            }
        });
        let target = |item: Item| match item {
            Item::Open(index, t) => Ok(Action::Thread(index, t.id())),
            Item::Closed(path, b) => Err((path.to_owned(), Want::Saved(b.clone()))),
        };
        let mut next = open.map(target);
        match project {
            Some((Source::Tab(index), _)) => next = Some(Ok(Action::NewThread(index))),
            Some((Source::File(path), true)) => next = Some(Err((path.to_owned(), Want::New))),
            Some((Source::File(path), false)) => {
                let path = path.to_owned();
                studio.open(&path);
                return;
            }
            None => {}
        }
        if let Some((id, folded)) = fold {
            self.folded.insert(id, folded);
        }
        if let Some((index, id, op)) = edit {
            studio.thread_owner_mut(index).edit_thread(id, op);
        } else if let Some((index, id)) = stop {
            studio.queue(Action::StopThread(index, id));
        } else {
            match next {
                Some(Ok(action)) => studio.queue(action),
                Some(Err((path, want))) => studio.open_closed_thread(&path, want),
                None => {}
            }
        }
    }
}
