use super::*;

impl Studio {
    pub(in crate::studio) fn project_window(&mut self, ctx: &Context) {
        if !self.projects.open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        let mut open = true;
        let mut action = None;
        let mut selected = None;
        let mut save = None;
        let mut abandon = false;
        let contents = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            let state = &mut self.projects;
            let available = !state.busy() && self.file_job.is_none();
            let mut source = state.source;
            ui.add_enabled_ui(available, |ui| {
                ui.horizontal(|ui| {
                    ui.ink_selectable_value(&mut source, Source::Recent, "Recent");
                    ui.ink_selectable_value(&mut source, Source::Cloud, "Cloud");
                    ui.ink_selectable_value(&mut source, Source::Browser, "Recover");
                    if source != Source::Recent
                        && !state.account.is_empty()
                        && (source == Source::Browser || !state.local_only)
                    {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.ink_button("Refresh").clicked()
                                && let Err(e) = state.list(source)
                            {
                                self.error = Some(e.to_string());
                            }
                        });
                    }
                });
            });
            if source != state.source
                && let Err(e) = state.list(source)
            {
                self.error = Some(e.to_string());
            }
            ui.separator();
            if state.busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(match &state.request {
                        Some(Request::List) => "Loading projects…",
                        Some(Request::Save(..)) => "Saving to Vibe cloud…",
                        Some(Request::End) => "Disconnecting…",
                        _ => "Opening project…",
                    });
                    if ui.ink_button("Stop waiting").clicked() {
                        abandon = true;
                    }
                    if state.saving() && ui.ink_button("Save as…").clicked() {
                        action = Some(Action::SaveAs);
                    }
                });
                if state.saving() {
                    label(ui, "If you stop waiting, the upload may still finish.");
                    if source == Source::Recent {
                        return;
                    }
                }
            }
            if source == Source::Recent {
                ui.horizontal(|ui| {
                    if button(ui, "Open file…", ACCENT).clicked() {
                        action = Some(Action::Open);
                    }
                    if ui.ink_button("New project").clicked() {
                        action = Some(Action::New);
                    }
                    if ui.ink_button("Open demo").clicked() {
                        action = Some(Action::Demo);
                    }
                });
                if state.recent.paths().is_empty() {
                    ui.add_space(10.);
                    label(ui, "Projects appear here as you open or edit them.");
                } else {
                    let find = ui.add(
                        TextEdit::singleline(&mut state.query)
                            .hint_text("Find a recent project · Enter opens")
                            .desired_width(f32::INFINITY),
                    );
                    if !find.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        find.request_focus();
                    }
                    let query = state.query.to_lowercase();
                    let matches: Vec<PathBuf> = state
                        .recent
                        .paths()
                        .iter()
                        .filter(|p| {
                            query.is_empty()
                                || p.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_lowercase()
                                    .contains(&query)
                        })
                        .cloned()
                        .collect();
                    if find.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && let Some(first) = matches.first()
                    {
                        selected = Some(first.clone());
                    }
                    if matches.is_empty() {
                        label(ui, "No recent project matches.");
                    }
                    let mut forget = None;
                    ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                        for path in &matches {
                            ui.horizontal(|ui| {
                                let file = path.file_name().unwrap_or_default().to_string_lossy();
                                if ui
                                    .add_sized(
                                        [332., 31.],
                                        InkButton::new(file.as_ref()).truncate(),
                                    )
                                    .on_hover_text(path.display().to_string())
                                    .clicked()
                                {
                                    selected = Some(path.clone());
                                }
                                if ui
                                    .ink_button("Forget")
                                    .on_hover_text("Remove from Recents. Keep the file.")
                                    .clicked()
                                {
                                    forget = Some(path.clone());
                                }
                            });
                        }
                    });
                    if let Some(path) = forget {
                        state.recent.forget(&path);
                    }
                }
                return;
            }
            if state.account.is_empty() {
                if state.link_problem || state.link.as_ref().is_some_and(|l| l.restoring) {
                    ui.horizontal(|ui| {
                        if state.link_problem {
                            label(ui, "Pairing unavailable.");
                        } else {
                            ui.spinner();
                            label(ui, "Waiting for your browser tab…");
                        }
                    });
                    ui.horizontal(|ui| {
                        if !state.link_problem
                            && let Some(link) = &state.link
                            && button(ui, "Resume", ACCENT).clicked()
                            && webbrowser::open(&link.url).is_err()
                        {
                            self.error = Some("Could not open your default browser.".into());
                        }
                        if button(
                            ui,
                            "Sign in again",
                            if state.link_problem { ACCENT } else { DIM },
                        )
                        .clicked()
                            && let Err(e) = state.forget().and_then(|_| state.start())
                        {
                            self.error = Some(e.to_string());
                        }
                        if ui.ink_button("Forget").clicked()
                            && let Err(e) = state.forget()
                        {
                            self.error = Some(e.to_string());
                        }
                    });
                    return;
                }
                if let Some(link) = &state.link {
                    let url = link.url.clone();
                    ui.label(title(format!("Match this code   {}", link.code), 18.).color(ACCENT));
                    label(
                        ui,
                        "Allow the browser to connect to Vibe on this computer. Keep the tab open while syncing.",
                    );
                    ui.horizontal(|ui| {
                        if ui.ink_button("Open browser again").clicked() {
                            let _ = webbrowser::open(&url);
                        }
                        if ui.ink_button("Cancel").clicked() {
                            state.disconnected();
                        }
                    });
                } else {
                    let cloud = source == Source::Cloud;
                    ui.label(title(
                        if cloud {
                            "Your Vibe account"
                        } else {
                            "Recover your songs"
                        },
                        17.,
                    ));
                    label(
                        ui,
                        if cloud {
                            "Sign in with the Google or Apple account you used in the web studio. Old songs open as copies. Your Producer account stays separate."
                        } else {
                            "Use the browser profile where you made your songs. Vibe reads a copy and leaves your originals untouched. Sign in for account-linked songs."
                        },
                    );
                    ui.add_space(5.);
                    if button(
                        ui,
                        if cloud {
                            "Sign in with browser"
                        } else {
                            "Connect browser"
                        },
                        ACCENT,
                    )
                    .clicked()
                        && let Err(e) = state.start()
                    {
                        self.error = Some(e.to_string());
                    }
                }
                return;
            }
            ui.horizontal(|ui| {
                let (slot, identity) = ui.allocate_exact_size(vec2(290., 27.), Sense::hover());
                let mut job =
                    text::LayoutJob::simple_singleline(state.account.clone(), bold(14.), MINT);
                job.wrap = text::TextWrapping::truncate_at_width(slot.width());
                let g = ui.painter().layout_job(job);
                ui.painter()
                    .galley(ink_origin(&g, slot.left_center(), Align::Min), g, MINT);
                identity.on_hover_text(&state.account);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            available,
                            InkButton::new(if state.local_only {
                                "Disconnect"
                            } else {
                                "Sign out"
                            }),
                        )
                        .clicked()
                    {
                        let cmd = if state.local_only {
                            "disconnect"
                        } else {
                            "signout"
                        };
                        if let Err(e) = state.send(json!({"type":cmd}), Request::End) {
                            self.error = Some(e.to_string());
                        }
                    }
                });
            });
            if source == Source::Cloud && state.local_only {
                label(ui, "Disconnect and sign in to use cloud projects.");
                return;
            }
            if source == Source::Cloud {
                if state.blocked() {
                    label(
                        ui,
                        "Sync paused. Check the cloud version before saving, or save a new copy.",
                    );
                }
                ui.add_enabled_ui(available, |ui| {
                    ui.horizontal(|ui| {
                        let linked = state.linked();
                        if button(
                            ui,
                            if linked {
                                "Sync changes"
                            } else {
                                "Save to cloud"
                            },
                            ACCENT,
                        )
                        .clicked()
                        {
                            save = Some(!linked);
                        }
                        if linked && ui.ink_button("Save a copy").clicked() {
                            save = Some(true);
                        }
                    });
                });
                label(
                    ui,
                    "Linked projects sync automatically, including audio. Use Save as for a local copy.",
                );
            } else {
                label(
                    ui,
                    "Browser copies open as new projects. Some instruments and effects may sound different.",
                );
            }
            if !state.busy() && !state.notice.is_empty() {
                label(ui, &state.notice);
            }
            ui.separator();
            if state.items.is_empty() {
                if !state.busy() {
                    label(
                        ui,
                        if source == Source::Cloud {
                            "No projects in this account yet."
                        } else {
                            "No matching projects in this browser profile."
                        },
                    );
                }
                return;
            }
            if state.items.len() > 6 {
                ui.add(
                    TextEdit::singleline(&mut state.query)
                        .hint_text("Find a project…")
                        .desired_width(f32::INFINITY),
                );
            }
            let query = state.query.to_lowercase();
            let now = now_ms();
            let mut pick = None;
            ui.add_enabled_ui(available, |ui| {
                ScrollArea::vertical()
                    .max_height(196.)
                    .id_salt("projects")
                    .show(ui, |ui| {
                        ui.set_width(423.);
                        ui.spacing_mut().item_spacing.y = 4.;
                        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                            for song in &state.items {
                                if !query.is_empty() && !song.name.to_lowercase().contains(&query) {
                                    continue;
                                }

                                let current = source == Source::Cloud
                                    && state.linked.as_ref().is_some_and(|s| s.id == song.id);
                                let entry = InkButton::selectable(current, title(&song.name, 14.))
                                    .right_text(
                                        RichText::new(song.detail(now)).size(12.).color(DIM),
                                    )
                                    .min_size(vec2(0., 34.))
                                    .truncate();
                                if ui.add(entry).on_hover_text(&song.name).clicked() {
                                    pick = Some(song.clone());
                                }
                            }
                        });
                    });
            });
            if let Some(song) = pick {
                let command = json!({
                    "type": "open",
                    "local": source == Source::Browser,
                    "id": song.id,
                    "revision": song.revision,
                });
                if let Err(e) = state.send(command, Request::Open(song)) {
                    self.error = Some(e.to_string());
                }
            }
        };
        studio_window(ctx, "Projects", &mut open, 440., contents);
        if abandon {
            self.stop_waiting();
        }
        if let Some(path) = selected {
            self.dropped = Some(path);
            action = Some(Action::Open);
        }
        if let Some(command) = action {
            open = false;
            self.queue(command);
        }
        if let Some(copy) = save {
            self.save_cloud(copy, None);
        }
        self.projects.open = open && !ctx.input(|i| i.key_pressed(Key::Escape));
    }
}
