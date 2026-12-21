//! Studio window chrome, modal prompts and file destinations.

use super::*;

/// Fixed studio dialogs use a real title row. The visible type and close glyph
/// share one midline, independent of the font's leading or the body layout.
pub(super) fn studio_window(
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
                .fill(PANEL)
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
            let (header, _) = ui.allocate_exact_size(vec2(width, 48.), Sense::hover());
            surface(
                ui.painter(),
                header.expand2(vec2(5., 0.)).shrink2(vec2(0., 1.)),
                &[PANEL.lerp_to_gamma(RAISED, 0.86), PANEL],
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
                p,
                header.left_bottom() - vec2(14., 0.),
                header.right_bottom() + vec2(14., 0.),
                BORDER,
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
                ui.heading("Vibe");
                ui.label(message);
                if button(ui, "OK", ACCENT).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.error = None
                }
            });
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
                        "Closing will stop {working} running Producer request(s)."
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
                    if (self.dirty || temporary_here) && button(ui, "Save", ACCENT).clicked() {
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
pub(super) fn dialog(title: &str, ext: &str, name: &str) -> Option<PathBuf> {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    FileDialog::new()
        .add_filter(title, &[ext])
        .set_file_name(format!("{clean}.{ext}"))
        .save_file()
}
