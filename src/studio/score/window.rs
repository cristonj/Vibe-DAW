//! The Sheet music window: what to show on top, the parts or the page setup
//! beside the music.
use super::*;

const SIDE: f32 = 270.;
/// The names of settings, with their controls lined up after them.
const NAMES: f32 = 92.;

/// What was asked for in the Export menu.
enum Export {
    Pdf,
    Print,
    Xml,
}

impl Score {
    fn section(&mut self, ui: &mut Ui, s: &Studio, narrow: bool) {
        let p = &s.project;
        let end = p.meter.bar_before(p.beats());
        ui.ink_menu_button("Section", |ui| {
            if ui.ink_button("Whole song").clicked() {
                self.first = 1;
                self.last = end;
                ui.close()
            }
            if let Some((a, b)) = s.selected_range
                && ui.ink_button("Selected bars").clicked()
            {
                self.range(p, a, b);
                ui.close()
            }
            if ui.ink_button("Loop range").clicked() {
                self.range(p, p.loop_start, p.loop_end);
                ui.close()
            }
            if let Some(c) = s.selected()
                && ui.ink_button("Current clip").clicked()
            {
                self.range(p, c.start, c.end());
                ui.close()
            }
            let mut cues: Vec<_> = (p.cues.iter())
                .filter(|c| !c.lyric && c.start < p.beats())
                .collect();
            if cues.is_empty() {
                return;
            }
            cues.sort_by(|a, b| a.start.total_cmp(&b.start));
            ui.separator();
            ScrollArea::vertical().max_height(235.).show(ui, |ui| {
                for (i, c) in cues.iter().enumerate() {
                    let name = format!("{}   {}", p.meter.bar_at(c.start), c.text);
                    if ui.ink_button(name).clicked() {
                        let to = if c.length > 0. {
                            c.start + c.length
                        } else {
                            cues.get(i + 1).map_or(p.beats(), |n| n.start)
                        };
                        self.range(p, c.start, to);
                        ui.close();
                    }
                }
            });
        });
        if !narrow {
            label(ui, "Bars");
        }
        ui.add(number_key(DragValue::new(&mut self.first).range(1..=end)));
        self.last = self.last.max(self.first);
        label(ui, "to");
        ui.add(number_key(
            DragValue::new(&mut self.last).range(self.first..=end),
        ));
    }
    fn controls(&mut self, ui: &mut Ui, s: &Studio, narrow: bool) {
        self.section(ui, s, narrow);
        ui.separator();
        ui.ink_menu_button(format!("Grid  1/{}", 96 / self.grid), |ui| {
            for i in GRIDS {
                if ui
                    .ink_selectable_value(&mut self.grid, i, format!("1/{}", 96 / i))
                    .clicked()
                {
                    ui.close()
                }
            }
            ui.separator();
            ui.add(switch(&mut self.thirds, "Triplets", MINT))
                .on_hover_text("Beats played in thirds are written as triplets.");
        });
        let last_page = (self.last - self.first) / PAGE_BARS;
        self.page = self.page.min(last_page);
        if last_page > 0 && !self.pages {
            let mut page = self.page + 1;
            ui.add(number_key(
                DragValue::new(&mut page)
                    .prefix("Page ")
                    .range(1..=last_page + 1),
            ));
            self.page = page - 1;
        }
        ui.ink_menu_button("Display", |ui| {
            let mut toggle = |on: &mut bool, name: &str, hint: &str| {
                let hit = ui.add(switch(on, name, MINT));
                if !hint.is_empty() {
                    hit.on_hover_text(hint);
                }
            };
            toggle(&mut self.names, "Note names", "");
            toggle(&mut self.fingers, "Fingering", "");
            toggle(&mut self.chords, "Chord diagrams", "");
            toggle(&mut self.markers, "Section markers", "");
            toggle(&mut self.muted, "Include muted clips", "");
            toggle(&mut self.follow, "Follow playback", "");
            if !self.pages {
                toggle(
                    &mut self.even,
                    "Even timing",
                    "Every beat takes the same room, so the marker moves at one speed.",
                );
                toggle(&mut self.paper, "Light paper", "");
            }
        });
        let shown = [(false, "Scroll"), (true, "Pages")];
        if segments(ui, &mut self.pages, &shown) && !self.pages {
            self.titles = false;
        }
    }
    /// Smaller, the size now, and larger.
    fn zooms(&mut self, ui: &mut Ui, narrow: bool) {
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 2.);
        if control(ui, Icon::ZoomOut, "", "Smaller", RAISED, FG).clicked() {
            self.zoom(-1.)
        }
        if !narrow {
            let now = InkButton::new(format!("{:.0}%", self.scale * 100.));
            let hit = ui.add(now.min_size(vec2(54., 0.)));
            if hit.on_hover_text("Back to 100%").clicked() {
                self.scale = 1.
            }
        }
        ui.spacing_mut().item_spacing.x = gap;
        if control(ui, Icon::ZoomIn, "", "Larger", RAISED, FG).clicked() {
            self.zoom(1.)
        }
    }
    /// Ctrl+wheel or a pinch over the music.
    fn pinch(&mut self, ui: &Ui, area: Rect) {
        if ui.rect_contains_pointer(area) && !Popup::is_any_open(ui.ctx()) {
            let by = ui.input(|i| i.zoom_delta());
            self.scale = (self.scale * by).clamp(ZOOM[0], ZOOM[1]);
        }
    }
    /// Which tracks to write down.
    fn tracks(&mut self, ui: &mut Ui, s: &Studio) {
        let p = &s.project;
        ui.horizontal(|ui| {
            for (name, hint) in [
                ("All", "Every track with notes"),
                ("Current", "The track you work on"),
                ("Selected", "Tracks with selected clips"),
            ] {
                let picked = |i: usize| match name {
                    "All" => true,
                    "Selected" => s.clips_selected.iter().any(|&(j, _)| i == j),
                    _ => s.track == i,
                };
                let enabled =
                    (p.tracks.iter().enumerate()).any(|(i, t)| picked(i) && readable(p, t));
                let hit = ui.add_enabled(enabled, InkButton::new(name));
                if hit.on_hover_text(hint).clicked() {
                    for (i, part) in self.parts.iter_mut().enumerate() {
                        part.on = picked(i);
                    }
                    self.focus = (self.parts.iter().zip(&p.tracks))
                        .position(|(part, t)| part.on && readable(p, t))
                        .unwrap_or(0);
                }
            }
        });
        ui.add_space(2.);
        for (i, (part, t)) in self.parts.iter_mut().zip(&p.tracks).enumerate() {
            if readable(p, t) {
                track(ui, part, t, i, &mut self.focus);
            }
        }
    }
    /// How the chosen part is written.
    fn part(&mut self, ui: &mut Ui, p: &Project) {
        let Some(part) = self.parts.get_mut(self.focus) else {
            return;
        };
        let Some(t) = p.tracks.get(self.focus).filter(|t| readable(p, t)) else {
            return;
        };
        ui.add(Label::new(title(&t.name, 13.5)).truncate());
        let named = if part.instrument.is_empty() {
            "Custom"
        } else {
            &part.instrument.clone()
        };
        let known = PARTS.iter().any(|k| k.0 == named && k.0 != "Custom");
        setting(ui, "Instrument", |ui| {
            choose(ui, named, |ui| {
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for &(name, clef, shift) in PARTS {
                        if ui.ink_selectable(part.instrument == name, name).clicked() {
                            part.set_instrument(name, clef, shift);
                            ui.close()
                        }
                    }
                });
            })
        });
        if !known {
            setting(ui, "Name", |ui| {
                let width = ui.available_width();
                field(ui, &mut part.instrument, width, 48);
            });
        }
        setting(ui, "Clef", |ui| {
            choose(ui, part.clef.info().0, |ui| {
                for clef in CLEFS {
                    let name = clef.info().0;
                    if ui
                        .ink_selectable_value(&mut part.clef, clef, name)
                        .clicked()
                    {
                        part.auto = false;
                        ui.close();
                    }
                }
            })
        });
        let tunings = hands::tunings(&part.instrument);
        if !tunings.is_empty() {
            setting(ui, "Show", |ui| {
                choose(ui, part.view.name(), |ui| {
                    for view in View::ALL {
                        if ui
                            .ink_selectable_value(&mut part.view, view, view.name())
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                })
            });
            setting(ui, "Tuning", |ui| {
                let name = part.tuning.map_or("Automatic", |i| tunings[i].name);
                choose(ui, name, |ui| {
                    let auto = ui.ink_selectable_value(&mut part.tuning, None, "Automatic");
                    if auto
                        .on_hover_text("The simplest tuning that reaches every note")
                        .clicked()
                    {
                        ui.close();
                    }
                    for (i, t) in tunings.iter().enumerate() {
                        if ui
                            .ink_selectable_value(&mut part.tuning, Some(i), t.name)
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                })
            });
        }
        setting(ui, "Written pitch", |ui| {
            let key = DragValue::new(&mut part.shift).range(-36..=36);
            ui.spacing_mut().interact_size = vec2(ui.available_width(), 30.);
            let hit = ui.add(number_key(
                key.custom_formatter(|v, _| interval(v))
                    .custom_parser(|text| {
                        let plain = text.replace('\u{2212}', "-");
                        let end = plain.find(char::is_alphabetic).unwrap_or(plain.len());
                        plain[..end].trim().trim_start_matches('+').parse().ok()
                    }),
            ));
            // Someone who sets it wants to see it.
            self.concert &= !hit.changed();
            hit.on_hover_text(
                "How far above the sound a player reads. A trumpet in B♭ reads 2 semitones higher.",
            );
        });
        ui.add_space(2.);
        ui.add(switch(&mut self.concert, "Concert pitch", MINT))
            .on_hover_text("Writes every part as it sounds. Off uses the written pitches.");
        if part.instrument == "Guitar" {
            ui.add(switch(&mut self.chords, "Chord diagrams", MINT))
                .on_hover_text("Where to put your fingers whenever the chord changes.");
        }
        let Some(guide) = hands::guide(&part.instrument) else {
            return;
        };
        if tunings.is_empty() || part.view == View::Notes {
            ui.add(switch(&mut self.fingers, "Fingering", MINT));
        }
        if self.fingers || !tunings.is_empty() && part.view != View::Notes {
            ui.label(RichText::new(guide).size(12.).color(DIM));
        }
    }
    /// What is written around the music, and the paper.
    fn sheet(&mut self, ui: &mut Ui, p: &Project, words: &mut sheet::Words) {
        for (name, text, hint) in [
            ("Title", &mut words.title, p.name.as_str()),
            ("Subtitle", &mut words.subtitle, "Optional"),
            ("Composer", &mut words.composer, "Optional"),
            ("Footer", &mut words.footer, "Such as © 2026"),
        ] {
            setting(ui, name, |ui| {
                let width = ui.available_width();
                let hit = field(ui, text, width, 120);
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
                if text.is_empty() && !hit.has_focus() {
                    let mut job = text::LayoutJob::simple_singleline(
                        hint.into(),
                        FontId::proportional(13.),
                        DIM,
                    );
                    job.wrap = text::TextWrapping::truncate_at_width(width - 14.);
                    let g = ui.painter().layout_job(job);
                    let at = hit.rect.left_center() + vec2(7., 0.);
                    let at = ink_origin(&g, at, Align::Min);
                    ui.painter().galley(at, g, DIM);
                }
            });
        }
        ui.add_space(4.);
        ui.separator();
        ui.add_space(4.);
        let setup = &mut self.setup;
        setting(ui, "Paper", |ui| {
            segments(ui, &mut setup.letter, &[(false, "A4"), (true, "Letter")]);
        });
        setting(ui, "Notes", |ui| {
            let sizes = [(0, "Small"), (1, "Medium"), (2, "Large")];
            ui.spacing_mut().button_padding.x = 5.;
            segments(ui, &mut setup.size, &sizes);
        });
        ui.add_space(2.);
        ui.add(switch(&mut setup.apart, "Each part on its own pages", MINT))
            .on_hover_text("One set of pages for every player, instead of a full score.");
        ui.add(switch(&mut self.markers, "Section markers", MINT));
    }
    fn sidebar(&mut self, ui: &mut Ui, s: &Studio, words: &mut sheet::Words) {
        let was = self.titles;
        ui.horizontal(|ui| {
            for (titles, name) in [(false, "Parts"), (true, "Title & paper")] {
                if tab(ui, name, self.titles == titles).clicked() {
                    self.titles = titles;
                }
            }
        });
        // The page is where a title shows.
        self.pages |= self.titles && !was;
        ui.add_space(4.);
        let room = ui.available_height();
        if self.titles {
            list(ui, ScrollArea::vertical().id_salt("titles"), |ui| {
                self.sheet(ui, &s.project, words);
            });
            return;
        }
        let area = ScrollArea::vertical().auto_shrink([false, true]);
        let tracks = area.id_salt("tracks").max_height((room * 0.5).max(110.));
        list(ui, tracks, |ui| self.tracks(ui, s));
        ui.add_space(4.);
        ui.separator();
        ui.add_space(4.);
        list(ui, ScrollArea::vertical().id_salt("part"), |ui| {
            self.part(ui, &s.project)
        });
    }
}

/// "+12 semitones", so the direction is never in doubt.
fn interval(v: f64) -> String {
    let n = v.round() as i32;
    let unit = if n.abs() == 1 {
        "semitone"
    } else {
        "semitones"
    };
    match n {
        0 => "As it sounds".into(),
        1.. => format!("+{n} {unit}"),
        _ => format!("\u{2212}{} {unit}", -n),
    }
}
fn setting<R>(ui: &mut Ui, name: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(NAMES, 30.), Sense::hover());
        text(
            ui.painter(),
            r.left_center(),
            Align2::LEFT_CENTER,
            name,
            13.,
            DIM,
        );
        ui.spacing_mut().item_spacing.x = 0.;
        control(ui)
    })
    .inner
}
/// A menu as wide as its column.
fn choose(ui: &mut Ui, now: &str, content: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), 28.);
    let key = InkButton::new(now).dropdown().min_size(size).truncate();
    let frame = glass_menu(ui);
    let hit = ui.add(key);
    Popup::menu(&hit)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(frame)
        .show(content);
}
/// One track: whether it is written down, its color, its name, and what a
/// recording is up to.
fn track(ui: &mut Ui, part: &mut Part, t: &Track, i: usize, focus: &mut usize) {
    let state = (!has_notes(t)).then(|| match &part.heard {
        _ if !part.on => "Recording",
        _ if part.listening => "Listening…",
        Some(r) if !has_notes(&r.track) => "No clear notes",
        _ => "From the recording",
    });
    let tall = if state.is_some() { 44. } else { 32. };
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::click());
    let p = ui.painter().clone();
    let chosen = *focus == i;
    quiet_face(&p, r, &hit, chosen);
    let mut inner = ui.new_child(
        UiBuilder::new()
            .id_salt(("part", i))
            .max_rect(r.shrink2(vec2(6., 0.)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let on = inner.add(switch(&mut part.on, "", MINT));
    let color = tint(t.tint, color(i));
    let x = r.left() + 47.;
    let bar = Rect::from_center_size(pos2(x, r.center().y), vec2(4., tall - 14.));
    p.rect_filled(bar, 2., color);
    let write = |text: &str, size: f32, ink: Color32, y: f32| {
        let mut job =
            text::LayoutJob::simple_singleline(text.into(), FontId::proportional(size), ink);
        job.wrap = text::TextWrapping::truncate_at_width(r.right() - x - 16.);
        let g = p.layout_job(job);
        p.galley(ink_origin(&g, pos2(x + 10., y), Align::Min), g, ink);
    };
    let ink = if part.on { FG } else { DIM };
    let up = if state.is_some() { 8. } else { 0. };
    write(&t.name, 13.5, ink, r.center().y - up);
    if let Some(state) = state {
        write(state, 12., DIM, r.center().y + 9.);
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, chosen, &t.name));
    if on.changed() || hit.on_hover_text(&t.name).clicked() {
        *focus = i;
    }
}

impl Studio {
    pub(in crate::studio) fn score_window(&mut self, ctx: &Context) {
        let id = self.score_id();
        if self.capture_target("score") {
            self.open_score(ctx);
            self.show_score(ctx);
        }
        let Some(mut opt) = ctx.data(|d| d.get_temp::<Score>(id)).filter(|o| o.open) else {
            return;
        };
        opt.sync(&self.project);
        opt.listen(&self.project, showcase::heard());
        opt.setup = self.producer.studio_prefs().sheet;
        if opt.parts.iter().any(|part| part.listening) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Below the transport and the tabs, above the footer, so both stay in reach.
        let screen = ctx.screen_rect();
        let mut place = Rect::from_min_max(
            pos2(screen.left() + 8., screen.top() + 103.),
            pos2(screen.right() - 8., screen.bottom() - 38.),
        );
        let mut close = false;
        let mut export = None;
        let mut words = sheet::Words::of(&self.project);
        let margin = Margin {
            left: 14,
            right: 14,
            top: 0,
            bottom: 12,
        };
        let frame = Frame::window(&ctx.style()).fill(PANEL).inner_margin(margin);
        place.max -= frame.total_margin().sum();
        Window::new("Sheet music")
            .id(id.with("window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_rect(place)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_min_size(ui.available_size());
                close = dialogs::title_row(ui, "Sheet music", 14.);
                let written = opt.active(&self.project).next().is_some();
                ui.add_space(3.);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8., 6.);
                    if self.play_score(ui) {
                        let bar = self.project.meter.bar_at(self.beat);
                        if !self.playing && !(opt.first..=opt.last).contains(&bar) {
                            self.seek(self.project.meter.bar_start(opt.first))
                        }
                        self.play()
                    }
                    ui.add_space(2.);
                    let narrow = ui.max_rect().width() < 860.;
                    opt.controls(ui, self, narrow);
                    opt.zooms(ui, narrow);
                    let ready = written && self.file_job.is_none();
                    let frame = glass_menu(ui);
                    let key = ui.add_enabled(ready, InkButton::new("Export").dropdown());
                    Popup::menu(&key)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .frame(frame)
                        .show(|ui| export = exports(ui));
                });
                ui.add_space(3.);
                ui.separator();
                let rect = ui.available_rect_before_wrap();
                let (side, page) = rect.split_left_right_at_x(rect.left() + SIDE);
                let side = side.with_max_x(side.right() - 14.);
                ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
                    ui.spacing_mut().item_spacing = vec2(5., 4.);
                    opt.sidebar(ui, self, &mut words);
                });
                opt.pinch(ui, page);
                ui.scope_builder(UiBuilder::new().max_rect(page), |ui| {
                    let (p, beat, playing) = (&self.project, self.beat, self.playing);
                    // Counted again: the list beside it can just have changed.
                    let seek = if opt.active(p).next().is_none() {
                        let text = opt.empty(p);
                        ui.centered_and_justified(|ui| label(ui, &text));
                        None
                    } else if opt.pages {
                        sheet::show(ui, p, &opt, &words, beat, playing)
                    } else {
                        page::show(ui, p, &opt, words.heading(p), beat, playing)
                    };
                    if let Some(beat) = seek {
                        self.seek(beat)
                    }
                });
                ui.allocate_rect(rect, Sense::hover());
            });
        if words != sheet::Words::of(&self.project) {
            words.store(&mut self.project);
        }
        let mut prefs = self.producer.studio_prefs();
        if prefs.sheet != opt.setup {
            prefs.sheet = opt.setup.clone();
            self.producer.set_studio_prefs(prefs);
        }
        if let Some(export) = export {
            self.export_sheet(&opt, export);
        }
        opt.open = !close;
        ctx.data_mut(|d| d.insert_temp(id, opt));
    }
    /// What a picture shows: `VIBE_CHORDS` is the first bar with chord diagrams,
    /// and `VIBE_PAGES` shows the pages.
    fn show_score(&self, ctx: &Context) {
        let bar = std::env::var("VIBE_CHORDS").ok();
        let bar = bar.and_then(|bar| bar.parse().ok());
        let pages = std::env::var_os("VIBE_PAGES").is_some();
        ctx.data_mut(|d| {
            let id = self.score_id();
            let opt = d.get_temp_mut_or_insert_with(id, || Score::new(&self.project));
            if let Some(bar) = bar {
                (opt.chords, opt.first) = (true, bar);
            }
            if pages {
                (opt.pages, opt.titles) = (true, true);
            }
        });
    }
    /// The same key as in the transport.
    fn play_score(&self, ui: &mut Ui) -> bool {
        let (r, hit) = ui.allocate_exact_size(vec2(46., 30.), Sense::click());
        let hint = if self.playing { "Pause" } else { "Play" };
        let p = ui.painter();
        let face = if self.playing {
            key_face(p, r, &hit, ACCENT, true)
        } else {
            if hit.clicked() {
                press_sound(ui.ctx());
            }
            brand_key(p, &hit, r.shrink2(vec2(0.7, 0.5)), 5.)
        };
        if hit.has_focus() {
            let ring = Stroke::new(1_f32, FG);
            p.rect_stroke(r.expand(1.), 7., ring, StrokeKind::Inside);
        }
        let glyph = if self.playing {
            Icon::Pause
        } else {
            Icon::Play
        };
        icon(p, face.center(), glyph, BASE);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(hint)
            .clicked()
    }
    fn export_sheet(&mut self, options: &Score, export: Export) {
        let options = options.clone();
        let name = &self.project.name;
        match export {
            Export::Pdf => self.ask_path(dialog("PDF", "pdf", name), move |s, path| {
                s.export_pages(path, options, false);
                Ok(())
            }),
            Export::Xml => self.ask_path(dialog("MusicXML", "musicxml", name), move |s, path| {
                s.export_score(path, options);
                Ok(())
            }),
            Export::Print => {
                let name = format!("{}.pdf", files::file_name(name));
                let path = std::env::temp_dir().join("Vibe sheet music").join(name);
                self.export_pages(path, options, true);
            }
        }
    }
}
fn exports(ui: &mut Ui) -> Option<Export> {
    let mut chosen = None;
    for (name, hint, export) in [
        ("PDF…", "Pages to share or read on a tablet", Export::Pdf),
        (
            "Print…",
            "Opens the pages in your PDF viewer, ready to print",
            Export::Print,
        ),
        (
            "MusicXML…",
            "Notes to edit in MuseScore, Sibelius, Finale or Dorico",
            Export::Xml,
        ),
    ] {
        if ui.ink_button(name).on_hover_text(hint).clicked() {
            chosen = Some(export);
            ui.close();
        }
    }
    chosen
}
