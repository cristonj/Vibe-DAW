//! Studio window chrome, modal prompts and file destinations.

use super::*;

/// A collapsed panel keeps the same top-left corner and leaves the expanded
/// resize state alone. Pinning locks the geometry without covering modal dialogs.
pub(crate) fn floating_window(
    ctx: &Context,
    id: Id,
    title: &str,
    state: &mut PanelState,
    default_size: Vec2,
    allow_auto: bool,
    content: impl FnOnce(&mut Ui),
) {
    if !state.open {
        return;
    }
    let collapsed = state.collapsed;
    let pinned = state.pinned;
    let screen = ctx.screen_rect();
    let limit = (screen.size() - vec2(30., 28.)).max(vec2(220., 90.));
    let size = state
        .size
        .map(Vec2::from)
        .filter(|v| v.is_finite())
        .unwrap_or(default_size)
        .min(limit);
    let font = bold(14.);
    let controls = if allow_auto { 96. } else { 64. };
    let compact =
        (ctx.fonts(|f| f.layout_no_wrap(title.into(), font.clone(), FG).size().x) + controls + 47.)
            .clamp(208., 360.)
            .min(limit.x);
    let session = ctx
        .data(|d| d.get_temp::<u64>(Id::new("floating session")))
        .unwrap_or_default();
    let mut window = Window::new(title)
        .id(id.with((session, collapsed)))
        .title_bar(false)
        .collapsible(false)
        .movable(!pinned)
        .resizable(!collapsed && !pinned)
        .frame(
            Frame::window(&ctx.style())
                .inner_margin(Margin {
                    top: 4,
                    bottom: if collapsed { 4 } else { 10 },
                    left: 9,
                    right: 9,
                })
                .corner_radius(12.)
                .fill(FLOATING),
        )
        .max_size(limit);
    if let Some(pos) = state.position.map(Pos2::from).filter(|p| p.is_finite()) {
        window = window.current_pos(pos);
    }
    window = if collapsed {
        window.fixed_size(vec2(compact, 32.))
    } else {
        window
            .default_size(size)
            .min_size(vec2(default_size.x.min(limit.x), 100.))
    };
    let result = window.show(ctx, |ui| {
        let width = if collapsed {
            compact
        } else {
            ui.available_width()
        };
        let (bar, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
        // Sense::click lets the enclosing window own drag gestures.
        let title_hit = ui
            .interact(
                bar.with_max_x(bar.right() - controls),
                id.with("title"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if title_hit.clicked() {
            state.collapsed = !collapsed;
        }
        let button = |x: f32, glyph: Icon, hint: &str, active: bool| {
            let rect = Rect::from_center_size(pos2(x, bar.center().y), Vec2::splat(28.));
            let hit = ui.interact(rect, id.with(hint), Sense::click());
            let face = quiet_face(ui.painter(), rect, &hit, active);
            icon(
                ui.painter(),
                face.center(),
                glyph,
                if active {
                    MINT
                } else if hit.hovered() {
                    FG
                } else {
                    DIM
                },
            );
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
            hit.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(hint)
        };
        let toggle = if collapsed {
            "Expand panel"
        } else {
            "Collapse panel"
        };
        title_hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, toggle));
        icon(
            ui.painter(),
            bar.left_center() + vec2(14., 0.),
            if collapsed {
                Icon::Collapse
            } else {
                Icon::Expand
            },
            if title_hit.hovered() { FG } else { DIM },
        );
        if button(bar.right() - 14., Icon::Close, "Close panel", false).clicked() {
            state.open = false;
        }
        if button(
            bar.right() - 46.,
            Icon::Pin,
            if pinned {
                "Unpin and move"
            } else {
                "Pin in place"
            },
            pinned,
        )
        .clicked()
        {
            state.pinned = !pinned;
        }
        if allow_auto {
            let more = button(bar.right() - 78., Icon::More, "Panel options", state.auto);
            Popup::menu(&more).frame(glass_menu(ui)).show(|ui| {
                if tick(ui, &mut state.auto, "Open pinned on new projects").changed() && state.auto
                {
                    state.pinned = true;
                }
            });
        }
        let mut job = text::LayoutJob::simple_singleline(title.into(), font, FG);
        job.wrap = text::TextWrapping::truncate_at_width((bar.width() - controls - 39.).max(10.));
        let g = ui.painter().layout_job(job);
        ui.painter().galley(
            ink_origin(&g, bar.left_center() + vec2(33., 0.), Align::Min),
            g,
            FG,
        );
        if !collapsed {
            ui.separator();
            let v = ui.visuals_mut();
            v.extreme_bg_color = FIELD_FILL;
            v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(23);
            v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(38);
            v.widgets.active.weak_bg_fill = Color32::from_white_alpha(50);
            v.widgets.noninteractive.bg_stroke.color = Color32::from_white_alpha(32);
            v.override_text_color = Some(FG.gamma_multiply(0.96));
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, content);
            state.size = Some(ui.min_size().into());
        }
    });
    if let Some(shown) = result {
        state.position = Some(shown.response.rect.min.into());
    }
    if collapsed != state.collapsed || pinned != state.pinned || !state.open {
        ctx.request_repaint();
    }
}

/// Work that goes on while you keep editing. It sits above the footer, clear of
/// the song, and has no close button because its own buttons end it.
pub(crate) fn notice_window(ctx: &Context, id: Id, name: &str, content: impl FnOnce(&mut Ui)) {
    Window::new(name)
        .id(id)
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0., -40.))
        .frame(
            Frame::window(&ctx.style())
                .fill(FLOATING)
                .inner_margin(Margin::symmetric(14, 11)),
        )
        .show(ctx, |ui| {
            ui.label(title(name, 14.));
            content(ui);
        });
}

/// Fixed studio dialogs use a real title row. The visible type and close glyph
/// share one midline, independent of the font's leading or the body layout.
pub(crate) fn studio_window(
    ctx: &Context,
    name: &str,
    open: &mut bool,
    width: f32,
    content: impl FnOnce(&mut Ui),
) {
    let mut dismiss = false;
    Window::new(name)
        .open(open)
        .frame(
            Frame::window(&ctx.style())
                .fill(FLOATING)
                .shadow(Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 4,
                    color: Color32::from_black_alpha(172),
                })
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 0,
                    bottom: 11,
                }),
        )
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(width);
            let v = ui.visuals_mut();
            v.extreme_bg_color = Color32::from_black_alpha(95);
            v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(21);
            v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(34);
            v.widgets.active.weak_bg_fill = Color32::from_white_alpha(46);
            v.widgets.inactive.bg_stroke = Stroke::new(1_f32, Color32::from_white_alpha(24));
            v.widgets.hovered.bg_stroke = Stroke::new(1_f32, Color32::from_white_alpha(48));
            v.override_text_color = Some(FG.gamma_multiply(0.96));
            let (header, _) = ui.allocate_exact_size(vec2(width, 48.), Sense::hover());
            // Follow the inside of the window border, including its rounded corners.
            let band = header.expand2(vec2(14., 0.));
            let mut chrome = ui.painter().clone();
            chrome.set_clip_rect(band.expand(0.5).intersect(ctx.screen_rect()));
            let light = Color32::from_white_alpha(5);
            let radius = ui.visuals().window_corner_radius.nw.saturating_sub(1);
            let seam = band.top() + f32::from(radius) + 1.;
            chrome.rect_filled(
                band.with_max_y(seam),
                CornerRadius {
                    nw: radius,
                    ne: radius,
                    ..CornerRadius::ZERO
                },
                light,
            );
            surface(
                &chrome,
                band.with_min_y(seam),
                &[light, Color32::TRANSPARENT],
            );
            let close =
                Rect::from_center_size(header.right_center() - vec2(15., 0.), vec2(30., 30.));
            let hit = ui.interact(close, ui.id().with("dismiss"), Sense::click());
            let p = ui.painter();
            centered_text(p, header.center(), name, bold(17.), FG);
            let face = quiet_face(p, close, &hit, false);
            icon(
                p,
                face.center(),
                Icon::Close,
                if hit.hovered() { FG } else { DIM },
            );
            line(
                &chrome,
                band.left_bottom(),
                band.right_bottom(),
                Color32::from_white_alpha(34),
            );
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close"));
            dismiss = hit
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Close")
                .clicked();
            ui.add_space(4.);
            content(ui);
        });
    if dismiss {
        *open = false;
    }
}

impl Studio {
    pub(super) fn dialogs(&mut self, ctx: &Context) {
        if let Some(message) = self.error.clone() {
            Modal::new("notice".into()).show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading("There’s a problem");
                ui.add(Label::new(&message).selectable(true));
                ui.horizontal(|ui| {
                    if primary(ui, "OK").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.error = None
                    }
                    // With the version and system a bug report asks for.
                    if ui.ink_button("Copy details").clicked() {
                        ui.ctx().copy_text(format!(
                            "Vibe {} on {} {}\n{message}",
                            env!("CARGO_PKG_VERSION"),
                            std::env::consts::OS,
                            std::env::consts::ARCH
                        ));
                        self.status = "Details copied".into();
                    }
                });
            });
        } else if self.question.is_some() {
            self.ask_question(ctx);
        } else if let Some(job) = &self.file_job
            && job.reading
        {
            let label = job.label;
            Modal::new("loading".into()).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(label);
                    if ui.ink_button("Cancel").clicked() {
                        self.file_job = None;
                    }
                });
            });
        } else if let Some(action) = self.pending {
            Modal::new("unsaved".into()).show(ctx, |ui| {
                ui.set_width(414.);
                let all = matches!(action, Action::Close);
                let (dirty, working, temporary) = self.close_details(all);
                ui.heading(if all { "Close Vibe?" } else { "Close project?" });
                if dirty > 0 {
                    ui.label(format!("Unsaved changes in {}.", self.project.name));
                    if dirty > 1 {
                        let others = (0..self.project_count())
                            .filter(|&i| i != self.project_index() && self.project_at(i).2)
                            .map(|i| self.project_at(i).0.name.as_str())
                            .collect::<Vec<_>>();
                        ui.colored_label(AMBER, format!("Also unsaved · {}", others.join(", ")));
                    }
                }
                if working > 0 {
                    ui.label(format!(
                        "Closing will stop {}.",
                        units::count(working, "running Producer request")
                    ));
                }
                let temporary_here = self.temporary_threads(self.project_index());
                if temporary_here {
                    ui.label(format!(
                        "Save {} to keep its Producer threads on this device.",
                        self.project.name
                    ));
                }
                if temporary > usize::from(temporary_here) {
                    ui.colored_label(AMBER, "Other projects have unsaved threads, too.");
                }
                if self.producer.has_work()
                    || (all && (0..self.project_count()).any(|i| self.project_at(i).1.has_work()))
                {
                    label(ui, "Unapplied previews close with the project.");
                }
                ui.horizontal(|ui| {
                    let proceed = ui
                        .ink_button(if dirty > 1 {
                            "Discard all and quit"
                        } else if dirty > 0 {
                            "Discard changes"
                        } else if all {
                            "Close Vibe"
                        } else {
                            "Close project"
                        })
                        .clicked();
                    if ui.ink_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                    {
                        self.pending = None;
                        self.projects.cancel_open();
                        self.dropped = None;
                    }
                    if (self.dirty || temporary_here) && primary(ui, "Save").clicked() {
                        self.save(false, Some(action));
                    }
                    if proceed {
                        self.pending = None;
                        if let Err(e) = self.perform(action) {
                            self.error = Some(e.to_string())
                        }
                    }
                });
            });
        }
    }
}
pub(super) fn dialog(title: &str, ext: &str, name: &str) -> Dialog {
    Dialog::save(format!("{}.{ext}", files::file_name(name))).filter(title, &[ext])
}
