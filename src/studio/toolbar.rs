//! Align transport and project actions on one baseline at every window width.
use super::shortcuts::Command as Hotkey;
use super::*;

const STRIP: f32 = 488.;
const SHORT_STRIP: f32 = 424.;
const STACKED_STRIP: f32 = 312.;
const ACTION_HEIGHT: f32 = 32.;
const GAP: f32 = 4.;
const PAIR_WIDTH: f32 = 2. * ACTION_HEIGHT + GAP;
const HISTORY_WIDTH: f32 = PAIR_WIDTH + GAP + ACTION_HEIGHT;
const SAVE_WIDTH: f32 = 68.;
const EXPORT_WIDTH: f32 = 72.;
const ACTIONS_WIDTH: f32 = SAVE_WIDTH + GAP + EXPORT_WIDTH + 2. * GAP + PAIR_WIDTH;

fn divider(p: &Painter, at: Pos2) {
    line(p, at - vec2(0., 9.), at + vec2(0., 9.), BORDER);
}

fn meter_label(ui: &mut Ui, label: &str, heading: bool) {
    let (font, ink) = if heading {
        (bold(15.), FG)
    } else {
        (FontId::proportional(12.), DIM)
    };
    let g = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let (r, hit) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter()
        .galley(ink_origin(&g, r.left_center(), Align::Min), g, ink);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), label));
}

/// The raised key every control in the top bar shares. A control that is on
/// stays pressed in and lighter.
pub(super) fn cap(p: &Painter, r: Rect, hit: &Response, on: bool) -> Rect {
    let fill = if on {
        RAISED.lerp_to_gamma(FG, 0.2)
    } else {
        RAISED
    };
    key_face(p, r, hit, fill, on)
}

fn icon_key(ui: &mut Ui, glyph: Icon, label: &str, selected: bool) -> Response {
    let (r, hit) = ui.allocate_exact_size(Vec2::splat(ACTION_HEIGHT), Sense::click());
    let p = ui.painter();
    let face = cap(p, r, &hit, selected);
    icon(p, face.center(), glyph, FG);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

enum Adornment {
    Menu,
    Leading(Icon),
}

fn action_key(
    ui: &mut Ui,
    label: &str,
    width: f32,
    adornment: Adornment,
    ink: Color32,
) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(width, ACTION_HEIGHT), Sense::click());
    let p = ui.painter();
    let open = matches!(adornment, Adornment::Menu)
        && Popup::is_id_open(ui.ctx(), Popup::default_response_id(&hit));
    let face = cap(p, r, &hit, open);
    let text = p.layout_no_wrap(label.into(), bold(13.5), ink);
    let center = face.center();
    let text_width = text.mesh_bounds.width();
    // Center the visible group, reserving 16 + 6 points for an icon or 8 + 8 for a menu.
    let x = match adornment {
        Adornment::Leading(glyph) => {
            icon(p, center - vec2((text_width + 6.) * 0.5, 0.), glyph, ink);
            11.
        }
        Adornment::Menu => {
            let at = center + vec2((text_width + 8.) * 0.5, 0.);
            p.add(Shape::line(
                vec![at - vec2(3.5, 1.5), at + vec2(0., 2.), at + vec2(3.5, -1.5)],
                Stroke::new(1.8_f32, DIM),
            ));
            -8.
        }
    };
    p.galley(
        ink_origin(&text, center + vec2(x, 0.), Align::Center),
        text,
        ink,
    );
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

fn action_item(ui: &mut Ui, title: &str, shortcut: &str) -> bool {
    let height = if ui.ctx().screen_rect().height() < 680. {
        21.
    } else {
        29.
    };
    let mut row = InkButton::new(title).min_size(vec2(ui.available_width(), height));
    if height < 27. {
        row = row.small();
    }
    if !shortcut.is_empty() {
        row = row.right_text(shortcut);
    }
    ui.add(row).clicked()
}

/// `axis` is the line the digits sit on. It can be off the middle of `r`, so
/// stacked readouts read as a pair while each keeps a tall target.
fn tempo(ui: &mut Ui, r: Rect, axis: f32, bpm: &mut f32) -> Response {
    let mut cell = ui.new_child(
        UiBuilder::new()
            .id_salt("tempo")
            .max_rect(r)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    cell.set_clip_rect(ui.clip_rect().intersect(r));
    let editing = cell.memory(|m| m.has_focus(cell.next_auto_id()));
    cell.spacing_mut().interact_size = r.size();
    cell.spacing_mut().button_padding = vec2(3., 2.);
    // Let DragValue own keyboard selection, parsing, fine drag and accessibility.
    // In display mode align the digits and unit to the same optical axis as the clock.
    if !editing {
        cell.set_opacity(0.);
    }
    let hit = cell
        .add(
            DragValue::new(bpm)
                .speed(0.25)
                .range(30.0..=300.)
                .max_decimals(2)
                .update_while_editing(false),
        )
        .named("Tempo");
    if !editing {
        let p = ui.painter();
        let stacked = r.height() < 25.;
        let reach = (axis - r.top()).min(r.bottom() - axis);
        let face = Rect::from_x_y_ranges(r.x_range(), axis - reach..=axis + reach);
        let r = quiet_face(p, face, &hit, false);
        let s = format!("{bpm:.2}");
        let s = s.strip_suffix('0').unwrap_or(&s);
        let g = p.layout_no_wrap(s.into(), bold(if stacked { 12.5 } else { 15.5 }), FG);
        let unit = p.layout_no_wrap("BPM".into(), bold(if stacked { 10. } else { 11.5 }), DIM);
        let left = r.center().x - (g.mesh_bounds.width() + unit.mesh_bounds.width() + 5.) * 0.5;
        let unit_x = left + g.mesh_bounds.width() + 5.;
        for (g, x, ink) in [(g, left, FG), (unit, unit_x, DIM)] {
            p.galley(ink_origin(&g, pos2(x, r.center().y), Align::Min), g, ink);
        }
    }
    hit
}

impl Studio {
    /// Shows and edits the tempo at the playhead.
    fn tempo_field(&mut self, ui: &mut Ui, r: Rect, axis: f32) {
        let key = Id::new(("tempo in hand", self.workspace.id));
        let beat = self.cursor_beat();
        // While a value is dragged or typed, playback moving on to another
        // tempo must not redirect the edit.
        let held = ui.data(|d| d.get_temp::<Option<usize>>(key));
        let source = held.unwrap_or_else(|| self.project.tempo_source(beat));
        let gliding = source
            .and_then(|i| self.project.tempo.get(i))
            .is_some_and(|t| t.beat > beat);
        let mut bpm = if gliding && held.is_none() {
            self.project.clock().bpm_at(beat.into()) as f32
        } else {
            *self.project.tempo_mut(source)
        };
        let hit = tempo(ui, r, axis, &mut bpm);
        if hit.changed() && (held.is_some() || !gliding) {
            *self.project.tempo_mut(source) = bpm;
        }
        let in_hand = hit.dragged() || hit.has_focus() || hit.is_pointer_button_down_on();
        ui.data_mut(|d| {
            if in_hand {
                d.insert_temp(key, source);
            } else {
                d.remove::<Option<usize>>(key);
            }
        });
        let place = match source.and_then(|i| self.project.tempo.get(i)) {
            Some(t) if gliding => format!(
                "Changing to {} by bar {}",
                t.bpm,
                self.project.meter.bar_at(t.beat)
            ),
            Some(t) => format!("From bar {}", self.project.meter.bar_at(t.beat)),
            None if !self.project.tempo.is_empty() => "From the start".into(),
            None => String::new(),
        };
        context_menu(&hit, |ui| {
            ui.set_width(210.);
            if !place.is_empty() {
                ui.weak(&place);
            }
            if action_item(ui, "Tap tempo", "") {
                self.tap_tempo(ui.ctx(), beat);
            }
            for (label, by) in [("Half", 0.5), ("Double", 2.)] {
                let value = *self.project.tempo_mut(source) * by;
                ui.add_enabled_ui(crate::model::BPM.contains(&value), |ui| {
                    if action_item(ui, label, "") {
                        *self.project.tempo_mut(source) = value;
                        ui.close();
                    }
                });
            }
            let bar = self.project.meter.bar_at(beat);
            let start = self.project.meter.bar_start(bar);
            let free = start > 0. && self.project.tempo.iter().all(|t| t.beat != start);
            if free && action_item(ui, &format!("Add a change at bar {bar}"), "") {
                let now = self.project.clock().bpm_at(start.into()) as f32;
                self.arrange_edit(|p| crate::edit::tempo(p, start, Some(now), false, false));
                ui.close();
            }
        });
        let hint = "Tempo in BPM · Drag or click to type · Right-click for Tap tempo";
        hit.on_hover_text(if place.is_empty() {
            hint.into()
        } else {
            format!("{hint}\n{place}")
        });
    }
    /// Each call is one tap. From the second on, they set the tempo at `beat`.
    pub(crate) fn tap_tempo(&mut self, ctx: &Context, beat: f32) {
        let now = ctx.input(|i| i.time);
        let taps = Id::new("tempo taps");
        let bpm = ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<crate::editor::tools::Taps>(taps)
                .tap(now)
        });
        if let Some(bpm) = bpm {
            let source = self.project.tempo_source(beat);
            *self.project.tempo_mut(source) = (bpm * 10.).round() / 10.;
        }
    }
    fn file_menu(&mut self, ui: &mut Ui, history: bool, export: bool) {
        let width = if ui.available_width() < 214. {
            50.
        } else {
            56.
        };
        let hit = action_key(ui, "File", width, Adornment::Menu, FG);
        self.capture_menu(&hit, "file");
        if export {
            self.capture_menu(&hit, "midi-selection");
        }
        Popup::menu(&hit).frame(glass_menu(ui)).gap(6.).show(|ui| {
            ui.set_width(248.);
            let height = (ui.ctx().screen_rect().bottom() - hit.rect.bottom() - 32.).max(140.);
            ui.spacing_mut().item_spacing.y = if height < 580. { 1. } else { 2. };
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if action_item(ui, "Find any action…", &self.key_hint(Hotkey::Palette)) {
                        self.palette.open = true;
                        ui.close();
                    }
                    if action_item(ui, "Projects…", &self.key_hint(Hotkey::Projects)) {
                        self.projects.open = true;
                        ui.close();
                    }
                    ui.separator();
                    for (name, shortcut, a) in [
                        ("New project", &*self.key_hint(Hotkey::New), Action::New),
                        ("Open…", &*self.key_hint(Hotkey::Open), Action::Open),
                        ("Fork project", &*self.key_hint(Hotkey::Fork), Action::Fork),
                        (
                            "Close project",
                            &*self.key_hint(Hotkey::Close),
                            Action::CloseProject,
                        ),
                        (
                            if self.autosaving() {
                                "Save now"
                            } else {
                                "Save"
                            },
                            &*self.key_hint(Hotkey::Save),
                            Action::Save,
                        ),
                        ("Save as…", &*self.key_hint(Hotkey::SaveAs), Action::SaveAs),
                        (
                            "Import audio or MIDI…",
                            &*self.key_hint(Hotkey::Import),
                            Action::Import,
                        ),
                        ("Open demo", "", Action::Demo),
                    ] {
                        if matches!(a, Action::Save | Action::Import) {
                            ui.separator();
                        }
                        if action_item(ui, name, shortcut) {
                            self.queue(a);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if export {
                        self.stem_menu(ui);
                        if action_item(ui, "Export audio…", &self.key_hint(Hotkey::Export)) {
                            self.queue(Action::Wav);
                            ui.close();
                        }

                        if action_item(ui, "Export MIDI…", "") {
                            self.queue(Action::Midi);
                            ui.close();
                        }
                        ui.separator();
                    }
                    let nested_score = height < 580. && export && history;
                    if !nested_score && action_item(ui, "Sheet music…", "") {
                        self.open_score(ui.ctx());
                        ui.close();
                    }
                    let hit = self.midi_menu_row(ui, "Arrangement", export);
                    eframe::egui::containers::menu::SubMenu::new().show(ui, &hit, |ui| {
                        ui.set_width(238.);
                        if crate::editor::context::item(ui, "Record MIDI…", "", None) {
                            self.open_midi();
                            ui.close();
                        }
                        let on = self.metronome.on;
                        let name = if on {
                            "Turn off metronome"
                        } else {
                            "Turn on metronome"
                        };
                        let keys = self.key_hint(Hotkey::Metronome);
                        if crate::editor::context::item(ui, name, &keys, None) {
                            self.metronome.on = !on;
                            ui.close();
                        }
                        if export {
                            if crate::editor::context::item(ui, "Export Vibe project…", "", None)
                            {
                                self.queue(Action::ExportProject);
                                ui.close();
                            }
                            if crate::editor::context::item(ui, "Export DAWproject…", "", None) {
                                self.export_exchange();
                                ui.close();
                            }
                            self.midi_scope(ui);
                        }
                        if nested_score
                            && crate::editor::context::item(ui, "Sheet music…", "", None)
                        {
                            self.open_score(ui.ctx());
                            ui.close();
                        }
                        if crate::editor::context::item(
                            ui,
                            "Teleprompter",
                            &self.key_hint(Hotkey::Teleprompter),
                            None,
                        ) {
                            self.prompt.open = true;
                            ui.close();
                        }

                        crate::editor::context::actions(ui, self)
                    });
                    if action_item(ui, "History", &self.key_hint(Hotkey::History)) {
                        self.history.versions.open = true;
                        self.history.versions.flush();
                        ui.close();
                    }
                    if history {
                        for (label, keys, enabled, action) in [
                            (
                                "Undo",
                                &*self.key_hint(Hotkey::Undo),
                                self.can_undo(),
                                Action::Undo,
                            ),
                            (
                                "Redo",
                                &*self.key_hint(Hotkey::AltRedo),
                                self.can_redo(),
                                Action::Redo,
                            ),
                        ] {
                            if ui
                                .add_enabled_ui(enabled, |ui| action_item(ui, label, keys))
                                .inner
                            {
                                self.queue(action);
                                ui.close();
                            }
                        }
                        ui.separator();
                    }
                    if action_item(ui, "Settings…", &self.key_hint(Hotkey::Settings)) {
                        self.settings_open = true;
                        ui.close();
                    }
                    // A narrow window has little room. Settings links to both.
                    if !history && action_item(ui, "Keyboard shortcuts…", "") {
                        self.settings_open = true;
                        self.book.page = super::settings::Page::Shortcuts;
                        ui.close();
                    }
                    if !history && action_item(ui, "Guide", "") {
                        ui.ctx().open_url(OpenUrl::new_tab(super::settings::GUIDE));
                        ui.close();
                    }
                    if action_item(ui, "Control sounds…", "") {
                        self.sounds.open = true;
                        ui.close();
                    }
                    #[cfg(windows)]
                    if matches!(self.pin, taskbar::Pin::Idle) {
                        ui.separator();
                        if action_item(ui, "Pin to taskbar…", "") {
                            self.pin = taskbar::Pin::new(true);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if action_item(ui, "Credits", "") {
                        self.credits = true;
                        ui.close();
                    }
                });
        });
    }
    fn stem_menu(&mut self, ui: &mut Ui) {
        use eframe::egui::containers::menu::{MenuConfig, SubMenu};
        let hit = ui.add(InkButton::new("Stems\u{2026}").submenu());
        // Ticking an option leaves the menu open.
        let stay = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        SubMenu::new().config(stay).show(ui, &hit, |ui| {
            let o = &mut self.stem_options;
            tick(ui, &mut o.master, "Include master processing");
            tick(ui, &mut o.normalize, "Normalize each stem");
            ui.add(egui::Slider::new(&mut o.tail, 0.0..=10.).text("Tail (s)"));
            if ui
                .add_enabled(
                    !self.exports.busy(),
                    egui::Button::new("Choose folder\u{2026}"),
                )
                .clicked()
            {
                self.ask_stem_folder();
                ui.close();
            }
        });
    }
    pub(super) fn ask_stem_folder(&mut self) {
        self.ask_path(Dialog::folder(), |s, folder| {
            s.export_stem_folder(folder);
            Ok(())
        });
    }
    fn export_stem_folder(&mut self, folder: std::path::PathBuf) {
        let stems = self.stem_options;
        self.start_export("Stems", folder, move |song, folder, progress| {
            stems.export(song, folder, progress)
        });
    }
    fn midi_menu_row(&self, ui: &mut Ui, title: &str, show_in_capture: bool) -> Response {
        use eframe::egui::containers::menu::{MenuState, SubMenu};
        let hit = ui.add(InkButton::new(title).submenu());
        if show_in_capture
            && self.capture.is_some()
            && std::env::var("VIBE_MENU").as_deref() == Ok("midi-selection")
        {
            MenuState::from_ui(ui, |state, _| {
                state.open_item = Some(SubMenu::id_from_widget_id(hit.id))
            });
        }
        hit
    }
    fn midi_scope(&mut self, ui: &mut Ui) {
        if self
            .project
            .tracks
            .get(self.track)
            .is_some_and(|t| t.sound != Sound::Audio && !t.bus)
        {
            let hit = self.midi_menu_row(ui, "Selected MIDI", true);
            eframe::egui::containers::menu::SubMenu::new().show(ui, &hit, |ui| {
                ui.set_width(180.);
                if action_item(ui, "Track…", "") {
                    self.queue(Action::MidiTrack);
                    ui.close();
                }
                if self.clip.is_some() && action_item(ui, "Clip…", "") {
                    self.queue(Action::MidiClip);
                    ui.close();
                }
            });
        }
    }
    fn export_menu(&mut self, ui: &mut Ui) {
        let hit = action_key(ui, "Export", EXPORT_WIDTH, Adornment::Menu, FG);
        self.capture_menu(&hit, "export");
        self.capture_menu(&hit, "midi-selection");
        Popup::menu(&hit).frame(glass_menu(ui)).gap(6.).show(|ui| {
            ui.set_width(211.);
            ui.spacing_mut().item_spacing.y = 2.;
            if action_item(ui, "Audio mix…", &self.key_hint(Hotkey::Export)) {
                self.queue(Action::Wav);
                ui.close();
            }
            self.stem_menu(ui);
            if action_item(ui, "Vibe project…", "") {
                self.queue(Action::ExportProject);
                ui.close();
            }
            if action_item(ui, "DAWproject…", "") {
                self.export_exchange();
                ui.close();
            }
            self.midi_scope(ui);
            if action_item(ui, "All MIDI…", "") {
                self.queue(Action::Midi);
                ui.close();
            }
        });
    }
    fn capture_menu(&self, hit: &Response, name: &str) {
        if self.capture_target(name) {
            Popup::open_id(&hit.ctx, Popup::default_response_id(hit));
        }
    }
    pub(crate) fn transport_meter(&self) -> &MeterMap {
        &self.project.meter
    }
    fn meter_picker(&mut self, ui: &mut Ui, rect: Rect) {
        let cursor = self.cursor_beat();
        let meter = &self.project.meter;
        let current = self.transport_meter().signature_at(cursor);
        let last = meter.bar_before(MAX_BEATS);
        let bar = meter.bar_at(cursor).min(last);
        let hit = ui.interact(rect, ui.id().with("meter"), Sense::click());
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&hit));
        let face = quiet_face(ui.painter(), rect, &hit, open);
        centered_text(
            ui.painter(),
            face.center(),
            &current.to_string(),
            bold(15.5),
            if open || hit.hovered() { FG } else { DIM },
        );
        hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Time signature · {current}"),
            )
        });
        let hit = hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Time signature · Edit from this bar or choose another");
        let draft = hit.id.with("draft");
        // Freeze the target bar while the transport keeps playing.
        if hit.clicked() {
            ui.data_mut(|d| d.remove::<(u32, Signature)>(draft));
        }
        self.capture_menu(&hit, "meter");
        Popup::menu(&hit)
            .gap(18.)
            .frame(Frame::popup(ui.style()).inner_margin(Margin {
                top: 0,
                ..Margin::same(11)
            }))
            .style(|style: &mut Style| {
                style.spacing.button_padding = vec2(9., 4.);
                style.spacing.interact_size = vec2(44., 28.);
                style.visuals.widgets.inactive.weak_bg_fill = RAISED;
            })
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let (mut bar, mut sig) = ui.data(|d| d.get_temp(draft)).unwrap_or((bar, current));
                let meter = &self.project.meter;
                ui.set_width(276.);
                ui.spacing_mut().item_spacing = vec2(5., 8.);
                if dialogs::title_row(ui, "Time signature", 11.) {
                    ui.close();
                }
                ui.horizontal(|ui| {
                    meter_label(ui, "From bar", false);
                    {
                        if ui
                            .add(
                                DragValue::new(&mut bar)
                                    .range(1..=last)
                                    .speed(0.1)
                                    .update_while_editing(false),
                            )
                            .on_hover_text("First bar of the new time signature")
                            .changed()
                        {
                            sig = meter.signature_at(meter.bar_start(bar));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 4.;
                    let width = (ui.available_width() - 5. * ui.spacing().item_spacing.x) / 6.;
                    for (n, d) in [(3, 4), (4, 4), (5, 4), (6, 8), (7, 8), (12, 8)] {
                        let value = Signature::new(n, d);
                        if ui
                            .add(
                                InkButton::selectable(sig == value, value.to_string())
                                    .min_size(vec2(width, 28.)),
                            )
                            .clicked()
                        {
                            sig = value;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    meter_label(ui, "Beats", false);
                    ui.add(
                        DragValue::new(&mut sig.numerator)
                            .range(1..=32)
                            .speed(0.1)
                            .update_while_editing(false),
                    );
                    ui.add_space(5.);
                    meter_label(ui, "Unit", false);
                    ui.spacing_mut().button_padding.x = 4.;
                    let width = (ui.available_width() - 4. * ui.spacing().item_spacing.x) / 5.;
                    for den in [1, 2, 4, 8, 16] {
                        if ui
                            .add(
                                InkButton::selectable(sig.denominator == den, den.to_string())
                                    .min_size(vec2(width, 28.)),
                            )
                            .clicked()
                        {
                            sig.denominator = den;
                        }
                    }
                });
                meter_label(ui, "Clips and cues keep their original timing.", false);
                let mut edit = None;
                let markers = meter.changes();
                let marker = markers.binary_search_by_key(&bar, |m| m.bar).is_ok();
                ui.horizontal(|ui| {
                    if bar > 1 && marker && ui.ink_button("Remove change").clicked() {
                        edit = Some(None);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, &format!("Apply {sig}")).clicked() {
                            edit = Some(Some(sig));
                        }
                    });
                });
                if markers.len() > 1 {
                    ui.separator();
                    meter_label(ui, "Signature changes", false);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ScrollArea::vertical().max_height(118.).show_rows(
                        ui,
                        28.,
                        markers.len(),
                        |ui, rows| {
                            for change in &markers[rows] {
                                let row = InkButton::selectable(
                                    change.bar == bar,
                                    format!("Bar {}", change.bar),
                                )
                                .right_text(change.signature.to_string())
                                .min_size(vec2(ui.available_width() - 10., 28.));
                                if ui.add(row).clicked() {
                                    bar = change.bar;
                                    sig = change.signature;
                                }
                            }
                        },
                    );
                }
                ui.data_mut(|d| d.insert_temp(draft, (bar, sig)));
                if let Some(signature) = edit {
                    if let Err(err) = self.project.set_meter(bar, signature) {
                        self.error = Some(err.to_string());
                    }
                    ui.close();
                }
            });
    }
    fn transport(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect(
            r,
            9.,
            BASE,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let c = r.left_center();
        let repeat = self.project.repeat
            && self
                .selected_range
                .is_none_or(|range| range == (self.project.loop_start, self.project.loop_end));
        let stop = format!("Stop · {}\nAgain for bar 1", self.key_hint(Hotkey::Stop));
        let play = format!("Play or pause · {}", self.key_hint(Hotkey::Play));
        let looping = Hotkey::LoopToggle.tip(
            match (self.selected_range.is_some(), repeat) {
                (true, false) => "Loop the selected bars",
                (_, true) => "Stop looping",
                (false, false) => "Loop playback",
            },
            &self.producer,
        );
        let keys = [
            (Icon::Start, "Return to the beginning"),
            (Icon::Stop, stop.as_str()),
            (
                if self.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                play.as_str(),
            ),
            (Icon::Loop, looping.as_str()),
        ];
        let compact = r.width() < STRIP - 1.;
        let key_size = if compact { 28. } else { 34. };
        // Play is the key everyone reaches for, so it is the widest and the only bright one.
        let extra = if compact { 6. } else { 12. };
        let slot = |i: usize| {
            let left = 5. + (key_size + 4.) * i as f32 + if i > 2 { extra } else { 0. };
            let width = key_size + if i == 2 { extra } else { 0. };
            Rect::from_min_size(c + vec2(left, -17.), vec2(width, 34.))
        };
        for (i, (glyph, hint)) in keys.into_iter().enumerate() {
            if i == 3 {
                self.recording.place(r);
                self.record_button(ui, slot(3));
            }
            let key = slot(if i == 3 { 4 } else { i });
            let hit = ui
                .interact(key, ui.id().with(("transport", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if i == 2 {
                // The brand's own colors invite a press. Pause steps back to white.
                let face = if self.playing {
                    key_face(&p, key, &hit, ACCENT, true)
                } else {
                    if hit.clicked() {
                        press_sound(ui.ctx());
                    }
                    let face = brand_key(&p, &hit, key.shrink2(vec2(0.7, 0.5)), 5.);
                    if hit.has_focus() {
                        let ring = Stroke::new(1_f32, FG);
                        p.rect_stroke(key.expand(1.), 8., ring, StrokeKind::Inside);
                    }
                    face
                };
                icon(&p, face.center(), glyph, BASE);
            } else {
                let on = matches!(glyph, Icon::Loop) && repeat;
                let face = cap(&p, key, &hit, on);
                icon(&p, face.center(), glyph, FG);
            }
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
            if hit.on_hover_text(hint).clicked() {
                if matches!(glyph, Icon::Loop) {
                    toggle_sound(ui.ctx(), !repeat);
                }
                match glyph {
                    Icon::Start => self.seek(0.),
                    Icon::Stop => self.stop(),
                    Icon::Play | Icon::Pause => self.play(),
                    Icon::Loop => {
                        if let Some((a, b)) = self.selected_range {
                            self.arrange_edit(|p| crate::edit::set_loop(p, a, b, !repeat));
                        } else {
                            self.project.repeat = !repeat;
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        let stacked = r.width() < SHORT_STRIP - 1.;
        // The narrowest strip leaves it to its shortcut and File > Arrangement.
        let last = if stacked { 4 } else { 5 };
        if !stacked {
            self.metronome_key(ui, slot(5));
        }
        let meter_left = r.right() - if compact { 56. } else { 58. };
        // Distance from the strip's center to each stacked line.
        let line_offset = if stacked { 7.5 } else { 0. };
        let (clock, bpm) = if stacked {
            // Keep the entire lower row draggable for tempo and time signature
            // accessible at the right.
            let readout = r
                .with_min_x(slot(last).right() + 4.)
                .with_max_x(meter_left - 3.);
            (
                readout.with_max_y(c.y),
                readout.with_min_y(c.y).with_max_y(r.bottom() - 1.),
            )
        } else {
            let clock_right = r.right() - if compact { 148. } else { 158. };
            divider(&p, pos2(slot(last).right() + 5., c.y));
            divider(&p, pos2(clock_right, c.y));
            (
                r.with_min_x(slot(last).right() + 5.)
                    .with_max_x(clock_right)
                    .shrink2(vec2(0., 4.)),
                Rect::from_center_size(
                    pos2((clock_right + meter_left) * 0.5, c.y),
                    vec2(meter_left - clock_right - 6., 30.),
                ),
            )
        };
        let beat = self.cursor_beat();
        let (time, hint) = if self.count_time {
            (
                footer::time_text(&self.project.clock(), beat),
                "Minutes : seconds · Click for bars and beats",
            )
        } else {
            (
                self.transport_meter().place(beat),
                "Bar · beat · sixteenth · Click for minutes and seconds",
            )
        };
        let hit = ui
            .interact(clock, ui.id().with("position"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Position · {time}"),
            )
        });
        let size = if compact || time.len() > 9 { 14. } else { 17.5 };
        let g = p.layout_no_wrap(time, bold_digits(size), FG);
        let at = pos2(clock.center().x, c.y - line_offset);
        p.galley(ink_origin(&g, at, Align::Center), g, FG);
        if hit.on_hover_text(hint).clicked() {
            self.count_time ^= true;
        }
        self.tempo_field(ui, bpm, c.y + line_offset);
        light(&p, bpm, 5., self.glow.level(Mark::Tempo));
        divider(&p, pos2(meter_left, c.y));
        let meter = Rect::from_center_size(r.right_center() - vec2(30., 0.), vec2(50., 30.));
        self.meter_picker(ui, meter);
        light(&p, meter, 5., self.glow.level(Mark::Meter));
    }

    pub(super) fn wordmark_music(&self) -> Option<(f32, f32)> {
        self.playing.then(|| {
            let meter = self.transport_meter();
            (
                self.beat - meter.bar_start(meter.bar_at(self.beat)),
                self.meters.master.level(),
            )
        })
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let caption = caption::Caption::new(ui, self.integrated_header);
        let outer = caption.content;
        // Reserve non-overlapping banks before positioning the transport.
        // A compact window moves secondary commands to File. Its common
        // actions and all the transport controls stay available in one row.
        let room = outer.width();
        let history_menu = room < 904.;
        let export_menu = room < 810.;
        let icon_save = room < 968.;
        let history_width = if history_menu { 0. } else { HISTORY_WIDTH };
        let actions = ACTIONS_WIDTH
            - if icon_save {
                SAVE_WIDTH - ACTION_HEIGHT
            } else {
                0.
            }
            - if export_menu { EXPORT_WIDTH + GAP } else { 0. };
        let width = if room < 746. {
            STACKED_STRIP
        } else if room < 990. {
            SHORT_STRIP
        } else {
            STRIP
        };
        // The footer has the volume in a window with no room for it here.
        let volume = loudness::WIDTH + 2. * GAP;
        let left_bank = 152. + history_width;
        self.volume_above = room >= left_bank + width + 2. * GAP + actions + volume;
        let actions = actions + if self.volume_above { volume } else { 0. };
        let axis = ui
            .max_rect()
            .center()
            .x
            .max(outer.left() + left_bank + width / 2.)
            .min(outer.right() - actions - 2. * GAP - width / 2.);
        let strip = Rect::from_center_size(pos2(axis, outer.center().y), vec2(width, 42.));
        let left = outer.with_max_x(strip.left() - 2. * GAP);
        let right = outer.with_min_x(strip.right() + 2. * GAP);
        let mut title_end = left.right();
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let music = self.wordmark_music();
                self.wordmark.header(ui, music);
                ui.add_space(1.5 * GAP);
                self.file_menu(ui, history_menu, export_menu);
                title_end = ui.cursor().min.x;
                if history_menu {
                    return;
                }
                ui.add_space((ui.available_width() - HISTORY_WIDTH).max(0.));
                ui.add_enabled_ui(self.can_undo(), |ui| {
                    if icon_key(ui, Icon::Undo, "Undo", false)
                        .on_hover_text(format!("Undo · {}", self.key_hint(Hotkey::Undo)))
                        .clicked()
                    {
                        self.queue(Action::Undo)
                    }
                });
                ui.add_enabled_ui(self.can_redo(), |ui| {
                    if icon_key(ui, Icon::Redo, "Redo", false)
                        .on_hover_text(format!("Redo · {}", self.key_hint(Hotkey::AltRedo)))
                        .clicked()
                    {
                        self.queue(Action::Redo)
                    }
                });
                if icon_key(ui, Icon::History, "History", self.history.versions.open)
                    .on_hover_text(format!("Change log · {}", self.key_hint(Hotkey::History)))
                    .clicked()
                {
                    self.history.versions.open ^= true;
                    self.history.versions.flush();
                }
            },
        );
        self.transport(ui, strip);
        if self.volume_above {
            let size = vec2(loudness::WIDTH, ACTION_HEIGHT);
            let after = actions - 2. * GAP - size.x;
            let place = right.right_center() - vec2(after + 2. * GAP + size.x * 0.5, 0.);
            self.master_volume(ui, Rect::from_center_size(place, size));
        }
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(right)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let toggle = icon_key(ui, Icon::Producer, "Toggle Producer", self.show_producer)
                    .on_hover_text("Toggle Producer · Right-click to move");
                if toggle.clicked() {
                    self.show_producer = !self.show_producer;
                }
                toggle.context_menu(|ui| {
                    if ui
                        .add(InkButton::selectable(self.show_producer, "Show Producer"))
                        .clicked()
                    {
                        self.show_producer = !self.show_producer;
                        ui.close();
                    }
                    ui.separator();
                    for (left, name) in [(true, "Dock left"), (false, "Dock right")] {
                        if ui
                            .add(InkButton::selectable(self.producer_left == left, name))
                            .clicked()
                        {
                            self.producer_left = left;
                            self.show_producer = true;
                            ui.close();
                        }
                    }
                });
                if icon_key(ui, Icon::Settings, "Settings", self.settings_open)
                    .on_hover_text(format!("Settings · {}", self.key_hint(Hotkey::Settings)))
                    .clicked()
                {
                    self.settings_open = !self.settings_open;
                }
                ui.add_space(GAP);
                if !export_menu {
                    self.export_menu(ui);
                }
                if self.autosaving() || self.capture.is_some() {
                    let disconnected = self.projects.awaiting_link() || self.projects.blocked();
                    let (label, glyph, tint) = if disconnected {
                        ("Local", Icon::Save, AMBER)
                    } else if self.dirty {
                        ("Saving", Icon::Save, DIM)
                    } else {
                        ("Saved", Icon::Check, MINT)
                    };
                    let width = if icon_save { ACTION_HEIGHT } else { SAVE_WIDTH };
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(width, ACTION_HEIGHT), Sense::hover());
                    let p = ui.painter();
                    if icon_save {
                        icon(p, r.center(), glyph, tint);
                    } else {
                        let g = p.layout_no_wrap(label.to_string(), bold(13.), DIM);
                        icon(
                            p,
                            r.center() - vec2((g.mesh_bounds.width() + 4.) * 0.5, 0.),
                            glyph,
                            tint,
                        );
                        p.galley(
                            ink_origin(&g, r.center() + vec2(10., 0.), Align::Center),
                            g,
                            DIM,
                        );
                    }
                    hit.on_hover_ui(|ui| {
                        if disconnected {
                            ui.label("Sync paused. Open Projects to check the shared copy.");
                        } else if let Some(path) = &self.path {
                            ui.label(format!("Automatic saves · {}", path.display()));
                        } else if self.projects.linked() {
                            ui.label("Automatic saves · Linked project");
                        } else {
                            ui.label("Changes save automatically on this device");
                        }
                    });
                    return;
                }
                let ink = if self.dirty { AMBER } else { FG };
                let save = if icon_save {
                    let (rect, hit) =
                        ui.allocate_exact_size(Vec2::splat(ACTION_HEIGHT), Sense::click());
                    let face = cap(ui.painter(), rect, &hit, false);
                    icon(ui.painter(), face.center(), Icon::Save, ink);
                    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Save"));
                    hit.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    action_key(ui, "Save", SAVE_WIDTH, Adornment::Leading(Icon::Save), ink)
                };
                if save
                    .on_hover_text(format!("Save project · {}", self.key_hint(Hotkey::Save)))
                    .clicked()
                {
                    self.queue(Action::Save)
                }
            },
        );
        caption.show(
            ui,
            self,
            left.with_min_x(title_end + 2.)
                .with_max_x(left.right() - history_width - 2.),
            right.with_max_x(right.right() - actions - 2.),
        );
    }
}
