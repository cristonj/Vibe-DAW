use super::*;

impl Studio {
    pub(in crate::studio) fn project_window(&mut self, ctx: &Context) {
        if !self.projects.open {
            self.projects.recent.refreshed = false;
        }
        if !self.projects.open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        self.projects.recent.refresh_titles(ctx);
        let titles = self.recent_titles();
        let mut open = true;
        let mut action = None;
        let mut selected = None;
        let mut save = None;
        let mut abandon = false;
        let width = if self.projects.source == Source::Recent {
            488.
        } else {
            440.
        };
        let contents = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            let state = &mut self.projects;
            let available = !state.busy() && self.file_job.is_none();
            let mut source = state.source;
            ui.add_enabled_ui(available, |ui| {
                ui.horizontal(|ui| {
                    ui.ink_selectable_value(&mut source, Source::Recent, "Recent");
                    ui.ink_selectable_value(&mut source, Source::Cloud, "Connect");
                    ui.ink_selectable_value(&mut source, Source::Browser, "Recover");
                    if source != Source::Recent
                        && !state.account.is_empty()
                        && (source == Source::Browser || !state.local_only)
                        && !(source == Source::Browser && state.direct())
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
                        Some(Request::Save(..)) => "Syncing project…",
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
                    if button(ui, "Open file…", MINT).clicked() {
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
                    let (pick, forget) = recent_list(ui, state, &titles);
                    selected = pick;
                    if let Some(path) = forget {
                        state.recent.forget(&path);
                    }
                }
                return;
            }
            if state.connect_ui(ui, available) {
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
            if !state.direct() {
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
            }
            if source == Source::Cloud && state.local_only {
                label(ui, "Disconnect and sign in to use cloud projects.");
                return;
            }
            if source == Source::Cloud {
                if state.blocked() {
                    label(
                        ui,
                        "Sync paused. Check the shared version before saving, or save a new copy.",
                    );
                }
                // A host's own projects are all shared already.
                let hosting = state.pc.host && !state.linked();
                ui.add_enabled_ui(available && !hosting, |ui| {
                    if hosting {
                        return;
                    }
                    ui.horizontal(|ui| {
                        let linked = state.linked();
                        if button(
                            ui,
                            if linked {
                                "Sync changes"
                            } else if state.direct() {
                                "Share this project"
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
                    if state.pc.host {
                        "Every project on this computer is ready on your paired devices. New ones appear by themselves."
                    } else if state.direct() {
                        "Only shared copies sync, including audio. Use Save as for a local copy."
                    } else {
                        "Linked projects sync automatically, including audio. Use Save as for a local copy."
                    },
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
                            "No projects yet."
                        } else {
                            "No matching projects in this browser profile."
                        },
                    );
                }
                return;
            }
            if state.items.len() > 6 {
                ui.add(input_box(
                    TextEdit::singleline(&mut state.query)
                        .hint_text(RichText::new("Find a project…").color(DIM))
                        .desired_width(f32::INFINITY),
                    true,
                ));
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
                                    && match &song.path {
                                        Some(path) => self.path.as_ref() == Some(path),
                                        None => {
                                            state.linked.as_ref().is_some_and(|s| s.id == song.id)
                                        }
                                    };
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
            if let Some(path) = pick.as_mut().and_then(|song| song.path.take()) {
                selected = Some(path);
            } else if let Some(song) = pick {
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
        studio_window(ctx, "Projects", &mut open, width, contents);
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

/// File names and paths only. Never open a song or touch a network drive while drawing.
fn recent_list(
    ui: &mut Ui,
    state: &mut Projects,
    titles: &std::collections::HashMap<PathBuf, String>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    use super::super::thread_browser::{clipped, search};
    let cursor = ui.id().with("recent selection");
    let mut index = ui.data(|d| d.get_temp::<usize>(cursor)).unwrap_or_default();
    let focus = ui.memory(|m| m.focused().is_none()) && !Popup::is_any_open(ui.ctx());
    let (submit, changed) = search(ui, &mut state.query, focus, "Search songs or folders");
    let query = state.query.trim().to_lowercase();
    let edited = &state.recent.edited;
    let paths: Vec<_> = state
        .recent
        .paths()
        .iter()
        .filter(|p| {
            query.is_empty()
                || titles
                    .get(*p)
                    .is_some_and(|s| s.to_lowercase().contains(&query))
                || p.to_string_lossy().to_lowercase().contains(&query)
        })
        .collect();
    let mut pick = None;
    let mut forget = None;
    if changed {
        index = 0;
    }
    let key = |k| {
        ui.memory(|m| m.has_focus(ui.id().with("thread search")))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, k))
    };
    let up = key(Key::ArrowUp);
    let down = key(Key::ArrowDown);
    index = (index + usize::from(down))
        .saturating_sub(usize::from(up))
        .min(paths.len().saturating_sub(1));
    ui.data_mut(|d| d.insert_temp(cursor, index));
    if submit {
        pick = paths.get(index).map(|p| (*p).clone());
    }
    if paths.is_empty() {
        label(ui, "No matching songs. Try a different name or folder.");
    }
    ScrollArea::vertical()
        .id_salt("recent projects")
        .max_height(320.)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for (i, path) in paths.into_iter().enumerate() {
                let id = ui.id().with(path);
                let (row, _) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 10., 54.), Sense::hover());
                let body = Rect::from_min_max(row.min, row.max - vec2(38., 0.));
                let hit = ui.interact(body, id, Sense::click());
                if i == index && (changed || up || down) {
                    hit.scroll_to_me(None);
                }
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let folder = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .unwrap_or_default()
                    .to_string_lossy();
                // New songs are saved as "Name - 82307770". Leave the code out.
                let name = match stem.rsplit_once(" - ") {
                    Some((name, suffix))
                        if suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_hexdigit()) =>
                    {
                        name
                    }
                    _ => stem.as_ref(),
                };
                let detail = match edited.get(path) {
                    Some(at) => format!("{folder}  ·  Edited {at}"),
                    None => folder.into_owned(),
                };
                let name = titles
                    .get(path)
                    .map(String::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(name);
                hit.widget_info(|| {
                    WidgetInfo::selected(WidgetType::SelectableLabel, true, i == index, name)
                });
                let p = ui.painter();
                quiet_face(p, row, &hit, i == index);
                let center = row.left_center() + vec2(26., 0.);
                let seed = Id::new(path).value();
                let tint = color(seed as usize);
                p.rect_filled(
                    Rect::from_center_size(center, Vec2::splat(36.)),
                    8.,
                    PANEL.lerp_to_gamma(tint, 0.17),
                );
                for n in 0..5 {
                    let height = 5. + ((seed >> (n * 4)) & 15) as f32;
                    p.rect_filled(
                        Rect::from_center_size(
                            center + vec2((n as f32 - 2.) * 5., 0.),
                            vec2(3., height),
                        ),
                        1.5,
                        tint,
                    );
                }
                let at = row.left_center() + vec2(56., 0.);
                clipped(
                    p,
                    at - vec2(0., 9.),
                    body.width() - 60.,
                    name,
                    bold(14.),
                    FG,
                );
                clipped(
                    p,
                    at + vec2(0., 10.),
                    body.width() - 60.,
                    &detail,
                    FontId::proportional(12.),
                    DIM,
                );
                if hit.clicked() {
                    pick = Some(path.clone());
                }
                let hit = hit
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(path.display().to_string());
                let more = ui
                    .place(
                        Rect::from_center_size(
                            row.right_center() - vec2(20., 0.),
                            Vec2::splat(30.),
                        ),
                        InkButton::new("…").frame_when_inactive(false),
                    )
                    .on_hover_text("Project actions");
                let mut menu = |ui: &mut Ui| {
                    if ui.ink_button("Copy file path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                    if ui
                        .ink_button("Remove from Recents")
                        .on_hover_text("Keep the project file")
                        .clicked()
                    {
                        forget = Some(path.clone());
                        ui.close();
                    }
                };
                Popup::context_menu(&hit)
                    .frame(glass_menu(ui))
                    .show(&mut menu);
                Popup::menu(&more).frame(glass_menu(ui)).show(menu);
            }
        });
    (pick, forget)
}
