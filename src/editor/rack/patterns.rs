//! Patterns in the rack: choosing one, moving between its copies and adding
//! more of them.
use super::*;
use crate::{
    edit::{
        after_rack_pattern, delete_rack_pattern, new_rack_pattern, place_rack_pattern,
        rack_pattern_from, rack_patterns, rename_rack_pattern, resize_rack_pattern,
        room_for_rack_pattern, vary_rack_pattern,
    },
    model::HexId,
};
use std::ops::Range;

/// Below this width the toolbar shows icons without their names.
pub(super) const TIGHT: f32 = 700.;

/// What the pattern menu asked for.
enum Ask {
    Bars,
    Open(HexId),
    New,
    From,
    After,
    Vary,
    Rename(String),
    Delete,
}

impl Studio {
    /// The pattern on screen. Bars of the song show when there is none.
    pub(super) fn rack_pattern(&mut self) -> Option<RackPattern> {
        let id = self.rack.pattern?;
        let found = rack_patterns(&self.project)
            .into_iter()
            .find(|r| r.id == id);
        let places = found.as_ref().map(|r| r.places(&self.project));
        let near = |at: &f32| (at - self.rack.place).abs();
        match (found, places) {
            // A new pattern has no clips until its first step.
            (Some(r), Some(places)) if places.is_empty() && r.parts.is_empty() => Some(r),
            (Some(r), Some(places)) if !places.is_empty() => {
                // Its copy may have been moved or removed since.
                let nearest = places
                    .into_iter()
                    .min_by(|a, b| near(a).total_cmp(&near(b)));
                self.rack.place = nearest.unwrap();
                Some(r)
            }
            _ => {
                self.rack.pattern = None;
                self.rack.first = self.project.meter.bar_at(self.rack.place);
                None
            }
        }
    }
    /// Shows a pattern at the copy nearest to the playhead. One that is not in
    /// the song goes there first.
    pub(crate) fn open_rack_pattern(&mut self, id: HexId) {
        let Some(r) = rack_patterns(&self.project)
            .into_iter()
            .find(|r| r.id == id)
        else {
            return;
        };
        let cursor = self.cursor_beat();
        let places = r.places(&self.project);
        let inside = |at: &&f32| (**at..**at + r.length).contains(&cursor);
        let near = |at: &&f32| (**at - cursor).abs();
        let known = (places.iter().find(inside))
            .or_else(|| (places.iter()).min_by(|a, b| near(a).total_cmp(&near(b))));
        match known {
            Some(&at) => self.show_place(&r, at),
            // Nothing to copy yet, so it only needs a place for its first step.
            None if r.parts.is_empty() => {
                match room_for_rack_pattern(&self.project, cursor, r.length) {
                    Ok(at) => self.show_place(&r, at),
                    Err(e) => self.status = e.to_string(),
                }
            }
            None => {
                self.add_rack_pattern(id, cursor);
            }
        }
        self.dock = Dock::Rack;
    }
    /// Puts a copy in the song and shows it.
    pub(crate) fn add_rack_pattern(&mut self, id: HexId, beat: f32) -> bool {
        let mut at = 0.;
        let done = self.arrange_edit(|p| {
            let bar = p.meter.bar_start(p.meter.bar_at(beat));
            at = place_rack_pattern(p, id, bar)?;
            Ok(format!("Added a copy at bar {}", p.meter.bar_at(at)))
        });
        let all = rack_patterns(&self.project);
        if done && let Some(r) = all.iter().find(|r| r.id == id) {
            self.show_place(r, at);
        }
        self.dock = Dock::Rack;
        done
    }
    fn show_place(&mut self, r: &RackPattern, at: f32) {
        (self.rack.pattern, self.rack.place) = (Some(r.id), at);
        self.pick_place(r, at, None);
    }
    /// Picks the clips of one copy, so that listening and moving take them all.
    pub(super) fn pick_place(&mut self, r: &RackPattern, at: f32, first: Option<(usize, usize)>) {
        let ids = r.clips_at(&self.project, at);
        if !ids.is_empty() {
            self.set_clips(ids.into_iter().collect(), first);
            self.dock = Dock::Rack;
        }
        // A part that joins while the pattern repeats is heard on the next pass.
        let clips = r.clips_at(&self.project, at);
        let ids: Vec<_> = clips
            .iter()
            .map(|&(i, j)| self.project.tracks[i].clips[j].id.0)
            .collect();
        if let Some(section) = &mut self.section {
            section.join(&ids);
        }
    }

    pub(super) fn rack_bar(&mut self, ui: &mut Ui, shown: Option<&RackPattern>, bars: Range<f32>) {
        let tight = ui.available_width() < TIGHT;
        let all = rack_patterns(&self.project);
        let mut ask = None;
        let song = if tight { "Song" } else { "Bars of the song" };
        let name = shown.map_or(song, |r| &r.name);
        let button = ui
            .add(InkButton::new(name).min_size(vec2(96., 0.)).dropdown())
            .on_hover_text("Choose a pattern for the whole rack, or any bars of the song");
        if std::env::var("VIBE_VIEW").as_deref() == Ok("rackmenu") {
            Popup::open_id(&button.ctx, Popup::default_response_id(&button));
        }
        Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(210.)
            .show(|ui| {
                if ui
                    .ink_selectable(shown.is_none(), "Bars of the song")
                    .clicked()
                {
                    ask = Some(Ask::Bars);
                    ui.close();
                }
                if !all.is_empty() {
                    ui.separator();
                }
                ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                    for r in &all {
                        let uses = r.places(&self.project).len();
                        let note = match uses {
                            0 if r.parts.is_empty() => "empty".into(),
                            0 => "not in the song".into(),
                            n => format!("×{n}"),
                        };
                        let on = shown.is_some_and(|s| s.id == r.id);
                        if ui
                            .ink_selectable(on, format!("{}  {note}", r.name))
                            .clicked()
                        {
                            ask = Some(Ask::Open(r.id));
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if menu_item(ui, "New pattern", None) {
                    ask = Some(Ask::New);
                }
                let Some(r) = shown else {
                    if menu_item(ui, "Make one from these bars", None) {
                        ask = Some(Ask::From);
                    }
                    return;
                };
                let empty = r.parts.is_empty().then_some("Add a step first");
                if menu_item(ui, "New variation after it", empty) {
                    ask = Some(Ask::Vary);
                }
                crate::skin::submenu(ui, "Rename", |ui| {
                    // What is typed stays as it is, also while it is empty or
                    // ends in a space.
                    let id = Id::new(("rack pattern name", r.id));
                    let typed = ui.data(|d| d.get_temp::<String>(id));
                    let mut name = typed.unwrap_or_else(|| r.name.clone());
                    let field = field(ui, &mut name, 180., 60);
                    ui.data_mut(|d| {
                        if field.has_focus() {
                            d.insert_temp(id, name.clone());
                        } else {
                            d.remove::<String>(id);
                        }
                    });
                    if field.changed() && !name.trim().is_empty() && name.trim() != r.name {
                        ask = Some(Ask::Rename(name));
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        ui.close();
                    }
                });
                if menu_item(ui, "Delete it and its copies", None) {
                    ask = Some(Ask::Delete);
                }
            });
        if let Some(r) = shown {
            let empty = r.parts.is_empty();
            let words = if tight { "" } else { "Add after" };
            let add = InkButton::new(words).leading(Icon::Plus, MINT);
            if ui
                .add_enabled(!empty, add)
                .on_hover_text("Add after: play the pattern once more")
                .on_disabled_hover_text("Add a step first")
                .clicked()
            {
                ask = Some(Ask::After);
            }
        }
        let place = self.rack.place;
        let current = shown.cloned();
        match ask {
            None => (),
            Some(Ask::Bars) => {
                self.rack.pattern = None;
                self.rack.first = self.project.meter.bar_at(bars.start);
            }
            Some(Ask::Open(id)) => self.open_rack_pattern(id),
            Some(Ask::New) => {
                let (cursor, count) = (self.cursor_beat(), self.rack.bars);
                let mut made = None;
                self.arrange_edit(|p| {
                    let (id, at) = new_rack_pattern(p, cursor, count)?;
                    made = Some((id, at));
                    Ok(format!("New pattern at bar {}", p.meter.bar_at(at)))
                });
                if let Some((id, at)) = made {
                    (self.rack.pattern, self.rack.place) = (Some(id), at);
                }
            }
            Some(Ask::From) => {
                let mut made = None;
                let done = self.arrange_edit(|p| {
                    made = Some(rack_pattern_from(p, bars.start, bars.end)?);
                    Ok("Made a pattern from these bars".into())
                });
                if let (true, Some(id)) = (done, made) {
                    self.rack.place = bars.start;
                    self.rack.pattern = Some(id);
                }
            }
            Some(Ask::After) => {
                if let Some(r) = current {
                    let end = after_rack_pattern(&self.project, &r, place);
                    self.add_rack_pattern(r.id, end);
                }
            }
            Some(Ask::Vary) => {
                let Some(r) = current else { return };
                let end = after_rack_pattern(&self.project, &r, place);
                let mut made = None;
                let done = self.arrange_edit(|p| {
                    let at = place_rack_pattern(p, r.id, end)?;
                    made = Some((vary_rack_pattern(p, r.id, at)?, at));
                    Ok(format!("New variation at bar {}", p.meter.bar_at(at)))
                });
                if let (true, Some((id, at))) = (done, made) {
                    (self.rack.pattern, self.rack.place) = (Some(id), at);
                }
            }
            Some(Ask::Rename(name)) => {
                if let Some(r) = current {
                    self.arrange_edit(|p| {
                        rename_rack_pattern(p, r.id, &name)?;
                        Ok(format!("Renamed to {name}"))
                    });
                }
            }
            Some(Ask::Delete) => {
                if let Some(r) = current {
                    self.arrange_edit(|p| {
                        delete_rack_pattern(p, r.id)?;
                        Ok(format!("Deleted {}", r.name))
                    });
                }
            }
        }
    }

    /// Steps between the copies and sets how long the pattern is.
    pub(super) fn rack_places(&mut self, ui: &mut Ui, r: &RackPattern) {
        let places = r.places(&self.project);
        let place = self.rack.place;
        let at = places.iter().position(|p| (p - place).abs() < 1e-3);
        let bar = self.project.meter.bar_at(place);
        let mut go = None;
        let several = places.len() > 1;
        let back = at.filter(|&k| k > 0);
        if several
            && ui
                .add_enabled(back.is_some(), InkButton::new("‹"))
                .on_hover_text("Previous copy")
                .clicked()
        {
            go = back.map(|k| places[k - 1]);
        }
        let name = match (at, places.len()) {
            (Some(k), n) if n > 1 => format!("Bar {bar} · {} of {n}", k + 1),
            _ => format!("Bar {bar}"),
        };
        let width = if several { 112. } else { 58. };
        ui.add_sized([width, 27.], Label::new(title(name, 13.)));
        let on = at.filter(|&k| k + 1 < places.len());
        if several
            && ui
                .add_enabled(on.is_some(), InkButton::new("›"))
                .on_hover_text("Next copy")
                .clicked()
        {
            go = on.map(|k| places[k + 1]);
        }
        if let Some(at) = go {
            self.show_place(r, at);
        }
        ui.add_space(8.);
        let meter = self.project.meter.clone();
        let length = |bars| meter.bar_end(bar + bars - 1) - meter.bar_start(bar);
        let name = |bars: u32| match bars {
            1 => "1 bar".to_owned(),
            n => format!("{n} bars"),
        };
        let is = |bars: &u32| (r.length - length(*bars)).abs() < 1e-3;
        let now = (1..=64)
            .find(is)
            .map_or_else(|| format!("{} beats", r.length), name);
        let button = ui
            .add(InkButton::new(now).min_size(vec2(72., 0.)).dropdown())
            .on_hover_text("How long the pattern is. A longer one repeats what it has.");
        let mut chosen = None;
        Popup::menu(&button).width(110.).show(|ui| {
            for bars in [1, 2, 4, 8] {
                if ui.ink_selectable(is(&bars), name(bars)).clicked() {
                    chosen = Some(bars);
                }
            }
        });
        if let Some(bars) = chosen.filter(|bars| !is(bars)) {
            self.arrange_edit(|p| {
                resize_rack_pattern(p, r.id, length(bars))?;
                Ok(format!("{} now lasts {}", r.name, name(bars)))
            });
        }
    }
    /// Plays the pattern over and over with the rest of its effects.
    pub(super) fn rack_loop(&mut self, ui: &mut Ui, r: &RackPattern, tight: bool) {
        let on = self.section.as_ref().is_some_and(|s| s.looping);
        let words = match on {
            _ if tight => "",
            true => "Stop",
            false => "Loop",
        };
        let key = InkButton::selectable(on, words)
            .frame_when_inactive(true)
            .leading(
                if on { Icon::Stop } else { Icon::Loop },
                if on { FG } else { MINT },
            );
        if ui
            .add_enabled(!r.parts.is_empty(), key)
            .on_hover_text("Loop: repeat only this pattern while you change it")
            .clicked()
        {
            self.pick_place(r, self.rack.place, None);
            self.listen_selection(true);
        }
    }
}
