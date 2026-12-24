//! Arrangement menus queue edits until the track and clip drawing pass ends.

use super::arrangement::commands;
use super::clipboard::{Clipboard, room};
use super::menu::clicked;
pub(crate) use super::menu::item;
use super::*;
use crate::edit;
use crate::studio::shortcuts::Command;
use crate::studio::typing::folder_field;

pub(crate) mod colors;

pub(crate) fn submenu(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    let hit = ui.add(InkButton::new(name).min_size(vec2(202., 24.)).submenu());
    let stay = eframe::egui::containers::menu::MenuConfig::new()
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    eframe::egui::containers::menu::SubMenu::new()
        .config(stay)
        .show(ui, &hit, content);
}
type Edit = Box<dyn FnOnce(&mut Studio)>;
#[derive(Default)]
pub(super) struct Menus(Option<Edit>);
fn position(hit: &Response, x: f32, scale: f32, m: &MeterMap, grid: Snap) -> f32 {
    let pointer = menu::opening_position(hit);
    hit.ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<f32>(hit.id.with("menu-time"));
        if let Some(p) = pointer {
            *v = grid.snap(m, 0., (p.x - x) / scale).clamp(0., MAX_BEATS)
        }
        *v
    })
}

fn slice(s: &mut Studio) {
    let ids: Vec<_> = s
        .project
        .tracks
        .iter()
        .enumerate()
        .flat_map(|(i, t)| (0..t.clips.len()).map(move |j| (i, j)))
        .collect();
    let at = s.beat;
    s.arrange_edit(|p| edit::split_clips(p, &ids, false, &[at]));
}
pub(crate) fn actions(ui: &mut Ui, s: &mut Studio) {
    if clicked(ui, "Slice all at playhead") {
        slice(s)
    }
    let ids = s.target_clips();
    if !ids.is_empty() {
        if item(ui, "Split at playhead", &s.key_hint(Command::Split), None) {
            let at = s.beat;
            s.arrange_edit(|p| edit::split_clips(p, &ids, true, &[at]));
        }
        if clicked(ui, "Consolidate") {
            audio::jobs::render(s, ids, false)
        }
    }
    if item(ui, "Find and replace", &s.key_hint(Command::Find), None) {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("find-song"), true));
    }
}
impl Menus {
    pub(super) fn apply(self, s: &mut Studio) {
        if let Some(f) = self.0 {
            f(s)
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Studio) + 'static) {
        self.0 = Some(Box::new(f))
    }

    fn properties(&mut self, ui: &mut Ui, t: &Track, i: usize, j: Option<usize>) {
        submenu(ui, "Rename…", |ui| {
            let mut name = j.map_or(&t.name, |k| &t.clips[k].name).clone();
            let r = field(ui, &mut name, 180., 60);
            if r.changed() {
                self.edit(move |s| {
                    if let Some(k) = j {
                        let ids: Vec<_> = s.clip_ids(i, k).into_iter().collect();
                        s.arrange_edit(|p| edit::rename_clips(p, &ids, true, &name));
                    } else {
                        for k in track_ids(s, i) {
                            s.project.tracks[k].name = name.clone();
                        }
                    }
                })
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                ui.close()
            }
        });
        let initial = tint(j.and_then(|k| t.clips[k].tint), tint(t.tint, color(i)));
        if let Some(rgb) = colors::picker(ui, initial) {
            self.edit(move |s| {
                if let Some(k) = j {
                    let ids: Vec<_> = s.clip_ids(i, k).into_iter().collect();
                    s.arrange_edit(|p| edit::colour_clips(p, &ids, true, rgb));
                } else {
                    for k in track_ids(s, i) {
                        s.project.tracks[k].tint = rgb;
                    }
                }
            });
        }
    }

    fn paste(&mut self, ui: &mut Ui, p: &Project, i: usize, at: f32, (name, key): (&str, &str)) {
        let clips = match Clipboard::read(ui.ctx()) {
            Some(Clipboard::Clips(clips)) => clips,
            _ => vec![],
        };
        let reason = if clips.is_empty() {
            Some("Copy or cut a clip first".into())
        } else {
            room(p, &clips, i, at).err().map(|e| e.to_string())
        };
        if item(ui, name, key, reason.as_deref()) {
            self.edit(move |s| s.paste_clips(clips, i, at))
        }
    }

    pub(super) fn clip(
        &mut self,
        hit: &Response,
        s: &Studio,
        (i, j): (usize, usize),
        x: f32,
        scale: f32,
    ) {
        crate::skin::context_menu(hit, |ui| {
            let t = &s.project.tracks[i];
            let c = &t.clips[j];
            let key = |k: &str| crate::skin::command_key(k);
            let cut = item(ui, "Cut", &key("X"), None);
            if cut || item(ui, "Copy", &key("C"), None) {
                let ids: Vec<_> = s.clip_ids(i, j).into_iter().collect();
                let ctx = ui.ctx().clone();
                self.edit(move |s| {
                    s.copy_clips(&ctx, &ids);
                    if cut {
                        s.set_clips(ids.into_iter().collect(), Some((i, j)));
                        s.delete_selection()
                    }
                })
            }
            self.paste(ui, &s.project, i, s.beat, ("Paste", &key("V")));
            if item(
                ui,
                "Duplicate",
                &s.key_hint(Command::Duplicate),
                (s.clip_ids(i, j).len() == 1 && !t.fits(c.end(), c.length, None))
                    .then_some("No room immediately after this clip"),
            ) {
                self.edit(move |s| {
                    s.set_clips(s.clip_ids(i, j), Some((i, j)));
                    s.duplicate()
                })
            }
            if item(ui, "Delete", &s.key_hint(Command::Delete), None) {
                self.edit(move |s| {
                    s.set_clips(s.clip_ids(i, j), Some((i, j)));
                    s.delete_selection()
                })
            }
            ui.separator();
            let ids: Vec<_> = s.clip_ids(i, j).into_iter().collect();
            let here = position(hit, x, scale, &s.project.meter, s.arrange_grid());
            let split = s.key_hint(Command::Split);
            for (name, key, at) in [
                ("Split here", "Alt-click", here),
                ("Split at playhead", &*split, s.beat),
            ] {
                let inside = at > c.start && at < c.end();
                if item(ui, name, key, (!inside).then_some("Not inside this clip")) {
                    let ids = ids.clone();
                    self.edit(move |s| {
                        s.arrange_edit(|p| edit::split_clips(p, &ids, true, &[at]));
                    })
                }
            }
            submenu(ui, "Arrange", |ui| {
                for (name, op) in [
                    ("Glue", 0),
                    ("Crossfade", 1),
                    ("Group", 2),
                    ("Ungroup", 3),
                    ("Duplicate as linked", 4),
                    ("Make unique", 5),
                ] {
                    if clicked(ui, name) {
                        let ids = ids.clone();
                        self.edit(move |s| {
                            s.arrange_edit(|p| match op {
                                0 => edit::glue(p, &ids, None),
                                1 => commands::fade(p, &ids, false),
                                2 | 3 => edit::group(p, &ids, op == 2),
                                4 => commands::linked(p, &ids),
                                _ => edit::make_unique(p, &ids),
                            });
                        })
                    }
                }
                for (name, bounce) in [("Consolidate", false), ("Bounce selection", true)] {
                    if clicked(ui, name) {
                        audio::jobs::render(s, ids.clone(), bounce)
                    }
                }
            });
            if c.sample.is_some() {
                submenu(ui, "Takes", |ui| {
                    for (name, collect) in [("Collect takes", true), ("Flatten", false)] {
                        if clicked(ui, name) {
                            let ids = ids.clone();
                            self.edit(move |s| {
                                s.arrange_edit(|p| {
                                    if collect {
                                        edit::collect_takes(p, &ids)
                                    } else {
                                        edit::flatten(p, &ids)
                                    }
                                });
                            })
                        }
                    }
                    for (n, take) in c.takes.iter().enumerate() {
                        if clicked(ui, &format!("Use {}", take.name)) {
                            let ids = ids.clone();
                            self.edit(move |s| {
                                s.arrange_edit(|p| {
                                    for &id in &ids {
                                        edit::choose_take(p, id, n)?;
                                    }
                                    Ok("Changed takes".into())
                                });
                            })
                        }
                    }
                });
            }
            let start = s.arrange_grid().snap(&s.project.meter, 0., c.start);
            if item(
                ui,
                "Quantize start to grid",
                "",
                (!t.fits(start, c.length, Some(j)))
                    .then_some("Snapping would overlap another clip or exceed the timeline"),
            ) {
                self.edit(move |s| {
                    let mut project = s.project.clone();
                    for (a, b) in s.clip_ids(i, j) {
                        let t = &mut project.tracks[a];
                        let clip = &t.clips[b];
                        let pos = s.arrange_grid().snap(&project.meter, 0., clip.start);
                        if !t.fits(pos, clip.length, Some(b)) {
                            s.status = "Snapping would overlap another clip".into();
                            return;
                        }
                        t.clips[b].start = pos;
                    }
                    s.project = project;
                })
            }
            self.properties(ui, t, i, Some(j));
            if clicked(ui, if c.muted { "Unmute clip" } else { "Mute clip" }) {
                self.edit(move |s| {
                    let muted = !s.project.tracks[i].clips[j].muted;
                    let ids: Vec<_> = s.clip_ids(i, j).into_iter().collect();
                    s.arrange_edit(|p| edit::mute_clips(p, &ids, true, muted));
                })
            }
            if clicked(
                ui,
                if c.sample.is_some() {
                    "Open in editor"
                } else {
                    "Open in piano roll"
                },
            ) {
                self.edit(move |s| open(s, i, j))
            }
        });
    }

    /// Double-clicking a free spot on an audio track offers what can go there.
    pub(super) fn audio_lane(
        &mut self,
        hit: &Response,
        p: &Project,
        i: usize,
        x: f32,
        scale: f32,
        snap: Snap,
    ) {
        let key = hit.id.with("audio here");
        let mut open = None;
        if hit.double_clicked()
            && let Some(at) = hit.interact_pointer_pos()
        {
            hit.ctx.data_mut(|d| d.insert_temp(key, at - vec2(x, 0.)));
            open = Some(SetOpenCommand::Bool(true));
        }
        let Some(at) = hit.ctx.data(|d| d.get_temp::<Pos2>(key)) else {
            return;
        };
        let beat = snap.snap(&p.meter, 0., at.x / scale).clamp(0., MAX_BEATS);
        Popup::from_response(hit)
            .id(key)
            .at_position(at + vec2(x, 0.))
            .open_memory(open)
            .close_behavior(PopupCloseBehavior::CloseOnClick)
            .show(|ui| self.audio_here(ui, i, beat));
    }
    fn audio_here(&mut self, ui: &mut Ui, i: usize, beat: f32) {
        if clicked(ui, "Record here") {
            self.edit(move |s| {
                s.show_track(i);
                s.seek(beat);
                s.open_recording();
            })
        }
        if clicked(ui, "Import here…") {
            let track = Some(i);
            self.edit(move |s| s.import_here(crate::studio::library::Place { beat, track }))
        }
    }

    pub(super) fn grid(
        &mut self,
        hit: &Response,
        p: &Project,
        i: usize,
        x: f32,
        scale: f32,
        snap: Snap,
    ) {
        crate::skin::context_menu(hit, |ui| {
            let at = position(hit, x, scale, &p.meter, snap);
            let t = &p.tracks[i];
            if clicked(ui, "Slice all at playhead") {
                self.edit(slice)
            }
            self.paste(ui, p, i, at, ("Paste here", ""));
            if t.sound == Sound::Audio {
                self.audio_here(ui, i, at);
            }
            let mut c = pattern(&p.meter, at);
            let bar = c.start;
            let end = c.end().min(MAX_BEATS);
            c.start = at;
            let reason = if t.sound == Sound::Audio {
                Some("Choose an instrument track")
            } else {
                (!t.fits(at, c.length, None)).then_some("Choose an empty range for a full bar")
            };
            if item(ui, "Add MIDI clip here", "", reason) {
                self.edit(move |s| insert(s, i, c))
            }
            if clicked(ui, "Set loop to this bar") {
                self.edit(move |s| {
                    s.project.loop_start = bar;
                    s.project.loop_end = end;
                    s.project.repeat = true
                })
            }
            if clicked(ui, "Move playhead here") {
                self.edit(move |s| s.seek(at))
            }
        });
    }

    pub(super) fn track(&mut self, hit: &Response, s: &Studio, i: usize) {
        crate::skin::context_menu(hit, |ui| {
            let tracks = &s.project.tracks;
            let t = &tracks[i];
            let selected = track_ids(s, i);
            submenu(ui, "Track settings", |ui| {
                label(ui, "Folder");
                let ids = selected.iter().map(|&k| tracks[k].id.0).collect();
                folder_field(ui, ids, &t.folder);
                if clicked(ui, if t.disabled { "Enable" } else { "Disable" }) {
                    let ids = selected.clone();
                    let on = !t.disabled;
                    self.edit(move |s| {
                        s.arrange_edit(|p| {
                            for &k in &ids {
                                p.tracks[k].disabled = on;
                            }
                            Ok("Changed track playback".into())
                        });
                    })
                }
                for (name, clips) in [
                    ("Duplicate with clips", true),
                    ("Duplicate without clips", false),
                ] {
                    if clicked(ui, name) {
                        let ids = selected.clone();
                        self.edit(move |s| {
                            s.arrange_edit(|p| edit::duplicate_tracks(p, &ids, clips));
                        })
                    }
                }
            });
            self.properties(ui, t, i, None);
            if t.sound != Sound::Audio {
                submenu(ui, "Change instrument", |ui| {
                    for sound in Sound::SYNTHS {
                        if ui.ink_selectable(t.sound == sound, sound.name()).clicked() {
                            self.edit(move |s| {
                                for k in track_ids(s, i) {
                                    if s.project.tracks[k].sound != Sound::Audio {
                                        s.project.tracks[k].play(sound)
                                    }
                                }
                            });
                            ui.close()
                        }
                    }
                })
            }
            if clicked(ui, if t.mute { "Unmute" } else { "Mute" }) {
                self.edit(move |s| {
                    let on = !s.project.tracks[i].mute;
                    for k in track_ids(s, i) {
                        s.project.tracks[k].mute = on;
                    }
                })
            }
            if clicked(ui, if t.solo { "Unsolo" } else { "Solo" }) {
                self.edit(move |s| {
                    let on = !s.project.tracks[i].solo;
                    for k in track_ids(s, i) {
                        s.project.tracks[k].solo = on;
                    }
                })
            }
            ui.separator();
            for (name, dest) in [("Move up", i.wrapping_sub(1)), ("Move down", i + 1)] {
                if item(
                    ui,
                    name,
                    "",
                    (dest >= tracks.len()).then_some("Already at the edge"),
                ) {
                    self.edit(move |s| {
                        commands::reorder(s, i, dest);
                    })
                }
            }
            for (name, dest) in [("Insert track above", i), ("Insert track below", i + 1)] {
                if item(
                    ui,
                    name,
                    "",
                    (tracks.len() >= MAX_TRACKS).then_some("Track limit reached"),
                ) {
                    self.edit(move |s| {
                        let t = &s.project.tracks[i];
                        let new = Track::new(t.sound.name(), t.sound);
                        s.project.tracks.insert(dest, new);
                        s.project.remap(|k| Some(k + usize::from(k >= dest)));
                        s.select(dest, None)
                    })
                }
            }
            let several = format!("Delete {} tracks", selected.len());
            let delete = if selected.len() > 1 {
                &several
            } else {
                "Delete track"
            };
            if clicked(ui, delete) {
                self.edit(move |s| {
                    let ids = track_ids(s, i);
                    s.delete_tracks(&ids)
                })
            }
        });
    }

    pub(super) fn ruler(
        &mut self,
        hit: &Response,
        s: &Studio,
        x: f32,
        scale: f32,
        cue: Option<usize>,
    ) {
        crate::skin::context_menu(hit, |ui| {
            let p = &s.project;
            let at = position(hit, x, scale, &p.meter, s.arrange_grid());
            if clicked(ui, "Move playhead here") {
                self.edit(move |s| s.seek(at))
            }
            let whole = (p.loop_start, p.loop_end) == p.whole() && s.selected_range.is_none();
            if item(
                ui,
                "Loop the whole song",
                "",
                whole.then_some("The loop is the whole song"),
            ) {
                self.edit(Studio::loop_whole_song)
            }
            if item(
                ui,
                "Set loop start here",
                "",
                (at + 0.25 > p.loop_end).then_some("Choose a position before loop end"),
            ) {
                self.edit(move |s| s.project.loop_start = at)
            }
            if item(
                ui,
                "Set loop end here",
                "",
                (at < p.loop_start + 0.25).then_some("Choose a position after loop start"),
            ) {
                self.edit(move |s| s.project.loop_end = at)
            }
            if item(
                ui,
                "Add cue here",
                "",
                (p.cues.len() >= 4096).then_some("Cue limit reached"),
            ) {
                self.edit(move |s| {
                    s.selected_cue = s.project.cues.len();
                    s.project.cues.push(Cue::new(at, "Marker", false));
                    s.dock = Dock::Cues;
                    s.panes.collapsed = false
                })
            }
            if let Some(k) = cue {
                if clicked(ui, "Rename cue…") {
                    self.edit(move |s| {
                        s.selected_cue = k;
                        s.dock = Dock::Cues;
                        s.panes.collapsed = false
                    })
                }
                if clicked(ui, "Delete cue") {
                    self.edit(move |s| {
                        s.remove_cues(k);
                    })
                }
            }
        });
    }
}

fn open(s: &mut Studio, i: usize, j: usize) {
    s.select(i, Some(j));
    s.dock = Dock::Editor;
    s.panes.collapsed = false
}

fn insert(s: &mut Studio, i: usize, c: Clip) {
    let t = &mut s.project.tracks[i];
    let j = t.clips.len();
    t.clips.push(c);
    open(s, i, j)
}

pub(crate) fn track_ids(s: &Studio, i: usize) -> Vec<usize> {
    if s.tracks_selected.len() > 1 {
        return s.tracks_with(i);
    }
    let mut ids: Vec<_> = s.clips_selected.iter().map(|id| id.0).collect();
    ids.dedup();
    if ids.contains(&i) { ids } else { vec![i] }
}
#[test]
fn split_and_glue_preserve_note_tails() {
    let mut p = Project::default();
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("A", 0., 4.);
    c.notes.push(Note::new(60, 1., 2., 1.));
    t.clips.push(c);
    p.tracks = vec![t];
    edit::split_clips(&mut p, &[(0, 0)], false, &[2.]).unwrap();
    assert_eq!(p.tracks[0].clips.len(), 2);
    assert_eq!(p.tracks[0].clips[1].notes[0].duration, 1.);
    edit::glue(&mut p, &[(0, 0), (0, 1)], None).unwrap();
    assert_eq!(p.tracks[0].clips[0].length, 4.);
}
