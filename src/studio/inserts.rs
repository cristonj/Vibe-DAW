//! Browse plugins and edit the insert rack for the selected track.

use super::*;
use crate::plugins::{self, Bends, Change, Editor, Entry, MAX_INSERTS, Progress, Slot, Survey};
use std::sync::Arc;

#[path = "instrument.rs"]
mod instrument;
mod slot_menu;
mod windows;
/// The height a long rack scrolls in.
const RACK: f32 = 246.;
/// What was done with an effect's handle. Heights are where the pointer is.
enum Moved {
    Up,
    Down,
    Held(f32),
    Dropped(f32),
}
type Entries = Vec<Arc<Entry>>;
enum Loaded {
    Paths(Vec<PathBuf>),
    Classes(Entries),
    Survey(Survey),
}

#[derive(Default)]
pub(crate) struct Inserts {
    pub(crate) panel: crate::mixer::Panel,

    channel: Option<u64>,
    selection: usize,
    browsing: bool,
    search: String,
    paths: Vec<PathBuf>,
    choices: Entries,
    busy: Option<Receiver<Result<Loaded>>>,
    /// How far "Load all" is, and how many bundles it has.
    survey: Option<(Arc<Progress>, usize)>,
    /// Bundles that did not load, and why.
    failed: Vec<(PathBuf, String)>,
    note: Option<String>,
    /// A plug-in, or a folder of them, from the file dialog.
    chosen: Option<PathBuf>,
    asked: Option<(AutomationTarget, Ask)>,
    /// Open plug-in windows by channel and slot.
    windows: Vec<(u64, u64, Editor)>,
    /// The plug-in whose presets the browser should show.
    presets: Option<String>,
}

impl Studio {
    /// Adds an approved plug-in to the selected track.
    pub(super) fn insert_plugin(&mut self, uid: &str) -> Result<()> {
        self.insert_on(self.track, uid)
    }
    fn insert_on(&mut self, track: usize, uid: &str) -> Result<()> {
        let entry = plugins::lookup(uid).ok_or_else(|| anyhow::anyhow!("Plug-in unavailable"))?;
        let Some(t) = self.project.tracks.get_mut(track) else {
            anyhow::bail!("Select a track first")
        };
        self.inserts.select(t, entry)?;
        self.inserts.channel = Some(t.channel_id());
        Ok(())
    }
}

impl Inserts {
    pub(super) fn shown(&self) -> bool {
        self.channel.is_some()
    }
    pub(crate) fn open(&mut self, t: &Track) {
        self.channel = Some(t.channel_id());
        self.selection = 0;
        self.browsing = t.inserts.is_empty();
        self.search.clear();
        self.note = None;
        self.choices.clear();
        self.failed.clear();
        self.stop();
        self.busy = None;
    }
    /// Ends "Load all" early. What has loaded stays.
    fn stop(&mut self) {
        if let Some((progress, _)) = &self.survey {
            progress
                .stop
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn work(&mut self, f: impl FnOnce() -> Result<Loaded> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.note = None;
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn poll(&mut self, ctx: &Context, t: &mut Track) {
        let Some(rx) = &self.busy else { return };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(30));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("Plug-in scan stopped")),
            Ok(v) => v,
        };
        self.busy = None;
        self.survey = None;
        match result {
            Ok(Loaded::Paths(paths)) => {
                self.choices.clear();
                if paths.is_empty() {
                    self.note =
                        Some("No VST 3 bundles found. Choose a file or a custom folder.".into());
                }
                self.paths = paths;
            }
            // The bundle's only plug-in is the one that was asked for.
            Ok(Loaded::Classes(classes))
                if classes.len() == 1 && (!classes[0].instrument || t.sound != Sound::Audio) =>
            {
                if let Err(e) = self.select(t, classes[0].clone()) {
                    self.note = Some(e.to_string());
                }
            }
            Ok(Loaded::Classes(classes)) => {
                self.choices = classes;
                self.search.clear();
            }
            Ok(Loaded::Survey((found, failed))) => {
                self.paths.retain(|p| !found.iter().any(|e| e.path == *p));
                self.failed = failed;
                if let Err(e) = plugins::authorize_all(found) {
                    self.note = Some(e.to_string());
                }
            }
            Err(e) => self.note = Some(e.to_string()),
        }
    }
    fn select(&mut self, t: &mut Track, entry: Arc<Entry>) -> Result<()> {
        if entry.instrument && t.sound == Sound::Audio {
            anyhow::bail!("Select a MIDI track for an instrument")
        }
        let mut slot = entry.slot();
        if let Some(i) = t
            .inserts
            .iter()
            .position(|s| s.uid == entry.uid && (s.failed() || plugins::lookup(&s.uid).is_none()))
        {
            plugins::authorize(entry)?;
            // Keep the song's parameter edits when locating a missing module.
            slot.settings = t.inserts[i].settings.clone();
            slot.preset = t.inserts[i].preset.clone();
            slot.bends = t.inserts[i].bends;
            slot.id = t.inserts[i].id;
            slot.bypass = true;
            t.inserts[i] = slot;
            self.selection = i;
            self.note = Some("Located. Switch on the insert to hear it.".into());
        } else {
            if t.inserts.len() >= MAX_INSERTS {
                anyhow::bail!("This track has {MAX_INSERTS} inserts already")
            }
            if entry.instrument && t.inserts.first().is_some_and(|s| s.instrument) {
                anyhow::bail!("Remove the existing instrument to replace it")
            }
            if plugins::lookup(&entry.uid)
                .as_ref()
                .is_none_or(|e| !Arc::ptr_eq(e, &entry))
            {
                plugins::authorize(entry)?;
            }
            self.selection = if slot.instrument { 0 } else { t.inserts.len() };
            t.inserts.insert(self.selection, slot);
            self.note = None;
        }
        self.browsing = false;
        self.search.clear();
        self.choices.clear();
        Ok(())
    }
    fn browser(&mut self, ui: &mut Ui, t: &mut Track) {
        let available = ui.available_width();
        label(
            ui,
            "Only load VST 3 plug-ins you trust. They run inside Vibe.",
        );
        let mut file = None;
        ui.add_enabled_ui(self.busy.is_none(), |ui| {
            ui.horizontal(|ui| {
                if primary(ui, "Scan installed").clicked() {
                    self.work(|| Ok(Loaded::Paths(plugins::scan(None)?)));
                }
                // Bundles are folders on Linux, and some are plain files elsewhere.
                if !cfg!(target_os = "linux") && ui.add(InkButton::new("Choose file…")).clicked()
                {
                    let dialog = Dialog::file().filter("VST 3", &["vst3"]);
                    picker::ask(ui.ctx(), dialog, |s, paths| {
                        s.inserts.chosen = paths.into_iter().next();
                        Ok(())
                    });
                }
                if ui.add(InkButton::new("Choose folder…")).clicked() {
                    picker::ask(ui.ctx(), Dialog::folder(), |s, paths| {
                        s.inserts.chosen = paths.into_iter().next();
                        Ok(())
                    });
                }
                if !t.inserts.is_empty() && tab(ui, "Back to rack", false).clicked() {
                    self.browsing = false;
                    self.search.clear();
                }
            });
        });
        if self.busy.is_none()
            && let Some(path) = self.chosen.take()
        {
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("vst3"))
            {
                file = Some(path)
            } else {
                self.work(move || Ok(Loaded::Paths(plugins::scan(Some(&path))?)))
            }
        }
        if self.busy.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                let Some((progress, all)) = &self.survey else {
                    label(ui, "Checking plug-ins…");
                    return;
                };
                let done = progress.done.load(std::sync::atomic::Ordering::Relaxed);
                label(ui, &format!("Loaded {done} of {all}"));
                if tab(ui, "Stop", false).clicked() {
                    self.stop();
                }
            });
            return;
        }
        ui.add_space(4.);
        let mut selected = None;
        let mut all = false;
        let list = if self.choices.is_empty() {
            plugins::approved()
        } else {
            self.choices.clone()
        };
        let filter = self.search.to_lowercase();
        if list.len() + self.paths.len() > 5 {
            ui.add(input_box(
                TextEdit::singleline(&mut self.search)
                    .hint_text(RichText::new("Find a plug-in").color(DIM))
                    .desired_width(available),
                true,
            ));
        }
        ScrollArea::vertical()
            .id_salt("plugins")
            .max_height(247.)
            .show(ui, |ui| {
                ui.set_min_width(available - 16.);
                if !self.choices.is_empty() {
                    ui.horizontal(|ui| {
                        label(ui, "Choose a plug-in from this bundle");
                        if tab(ui, "Show library", false).clicked() {
                            self.choices.clear();
                        }
                    });
                } else if !list.is_empty() {
                    label(ui, "Library");
                }
                for entry in list {
                    if !entry.name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let kind = if entry.instrument {
                        "Instrument"
                    } else {
                        "Effect"
                    };
                    ui.horizontal(|ui| {
                        let relink = t.inserts.iter().any(|s| {
                            s.uid == entry.uid && (s.failed() || plugins::lookup(&s.uid).is_none())
                        });
                        if ui
                            .add_enabled(
                                !entry.instrument || t.sound != Sound::Audio,
                                InkButton::new(if relink { "Locate" } else { "Add" })
                                    .min_size(vec2(60., 27.)),
                            )
                            .clicked()
                        {
                            selected = Some(entry.clone());
                        }
                        ui.add_sized(
                            [available - 184., 27.],
                            Label::new(RichText::new(&entry.name).strong())
                                .truncate()
                                .halign(Align::Min),
                        )
                        .on_hover_text(entry.path.display().to_string());
                        label(ui, kind);
                    });
                }
                if self.choices.is_empty() && !self.paths.is_empty() {
                    ui.horizontal(|ui| {
                        label(ui, "Installed bundles");
                        if tab(ui, "Load all", false)
                            .on_hover_text(
                                "Loads each one outside Vibe first, so a plug-in that crashes is only named here",
                            )
                            .clicked()
                        {
                            all = true;
                        }
                    });
                    for path in &self.paths {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        if !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add(InkButton::new("Load").min_size(vec2(60., 27.)))
                                .clicked()
                            {
                                file = Some(path.clone());
                            }
                            ui.add_sized(
                                [available - 92., 27.],
                                Label::new(name.as_ref()).truncate().halign(Align::Min),
                            )
                            .on_hover_text(path.display().to_string());
                        });
                    }
                }
                if !self.failed.is_empty() {
                    label(ui, "Did not load");
                    for (path, why) in &self.failed {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        ui.add(
                            Label::new(RichText::new(format!("{name}  ·  {why}")).color(AMBER))
                                .truncate()
                                .halign(Align::Min),
                        )
                        .on_hover_text(path.display().to_string());
                    }
                }
            });
        ui.add_space(4.);
        vst_notice(ui);
        if all {
            let (paths, progress) = (self.paths.clone(), Arc::new(Progress::default()));
            self.failed.clear();
            self.survey = Some((progress.clone(), paths.len()));
            self.work(move || Ok(Loaded::Survey(plugins::survey(&paths, &progress)?)));
        }
        if let Some(path) = file {
            // A crash there names the plug-in and leaves the song open.
            let progress = Arc::new(Progress::default());
            self.failed.retain(|f| f.0 != path);
            self.survey = Some((progress.clone(), 1));
            self.work(move || {
                let (found, mut failed) = plugins::survey(&[path], &progress)?;
                match failed.pop() {
                    Some((_, why)) => anyhow::bail!("{why}"),
                    None => Ok(Loaded::Classes(found)),
                }
            });
        }
        if let Some(entry) = selected
            && let Err(e) = self.select(t, entry)
        {
            self.note = Some(e.to_string());
        }
    }
    /// The dots that move an effect in the rack. An instrument keeps its place.
    fn handle(&self, ui: &mut Ui, t: &Track, i: usize) -> Option<Moved> {
        let first = usize::from(t.inserts[0].instrument);
        let fixed = i < first || t.inserts.len() - first < 2;
        let sense = if fixed {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let (r, hit) = ui.allocate_exact_size(vec2(14., 27.), sense);
        if fixed {
            return None;
        }
        hit.widget_info(|| {
            egui::WidgetInfo::labeled(
                WidgetType::Button,
                true,
                format!("Move {}", t.inserts[i].name),
            )
        });
        let ink = if hit.hovered() || hit.dragged() || hit.has_focus() {
            FG
        } else {
            DIM
        };
        for (x, y) in [
            (-2.5, -5.),
            (2.5, -5.),
            (-2.5, 0.),
            (2.5, 0.),
            (-2.5, 5.),
            (2.5, 5.),
        ] {
            ui.painter()
                .circle_filled(r.center() + vec2(x, y), 1.3, ink);
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let key = |key| hit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let moved = if hit.drag_stopped() {
            pointer.map(|p| Moved::Dropped(p.y))
        } else if hit.dragged() {
            pointer.map(|p| Moved::Held(p.y))
        } else if i > first && key(Key::ArrowUp) {
            Some(Moved::Up)
        } else if i + 1 < t.inserts.len() && key(Key::ArrowDown) {
            Some(Moved::Down)
        } else {
            None
        };
        hit.on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("Drag to change the order");
        moved
    }
    fn rack(&mut self, ui: &mut Ui, t: &mut Track, accent: Color32, live: &controllers::Live) {
        self.selection = self.selection.min(t.inserts.len() - 1);
        let mut reset = None;
        let mut down = None;
        let mut remove = None;
        let mut up = None;
        let mut toggled = None;
        let mut held = None;
        let mut rows: Vec<Rect> = Vec::new();
        ScrollArea::vertical()
            .id_salt("rack")
            .max_height(RACK)
            .show(ui, |ui| {
                for (i, s) in t.inserts.iter().enumerate() {
                    ui.push_id(s.id.0, |ui| {
                        let row = ui.horizontal(|ui| {
                            if let Some(action) = self.handle(ui, t, i) {
                                match action {
                                    Moved::Up => up = Some(i),
                                    Moved::Down => down = Some(i),
                                    Moved::Held(at) => held = Some((i, at, false)),
                                    Moved::Dropped(at) => held = Some((i, at, true)),
                                }
                            }
                            let mut on = !s.bypass;
                            if ui
                                .add(switch(&mut on, "", accent))
                                .on_hover_text("Enable or bypass")
                                .changed()
                            {
                                toggled = Some(i)
                            }
                            let kind = if s.instrument { "Instrument" } else { "FX" };
                            let missing = s.failed() || plugins::lookup(&s.uid).is_none();
                            let c = if missing {
                                AMBER
                            } else if s.bypass {
                                DIM
                            } else {
                                FG
                            };
                            let name = format!("{}   {}", i + 1, s.name);
                            let hit = ui
                                .allocate_ui_with_layout(
                                    vec2(314., 27.),
                                    Layout::top_down_justified(Align::Min),
                                    |ui| {
                                        ui.add(
                                            InkButton::selectable(
                                                self.selection == i,
                                                RichText::new(name).color(c),
                                            )
                                            .min_size(vec2(0., 27.))
                                            .truncate(),
                                        )
                                    },
                                )
                                .inner
                                .on_hover_text(&s.name);
                            match slot_menu::action(&hit, t, i) {
                                Some("Bypass") => toggled = Some(i),
                                Some("Move up") => up = Some(i),
                                Some("Move down") => down = Some(i),
                                Some("Remove") => remove = Some(i),
                                Some("Reset parameters") => reset = Some(i),
                                _ => {}
                            }
                            if hit.clicked() {
                                self.selection = i;
                                self.search.clear();
                            }
                            ui.add_sized(
                                [75., 27.],
                                Label::new(
                                    RichText::new(if missing { "Unavailable" } else { kind })
                                        .color(if missing { AMBER } else { DIM })
                                        .size(12.),
                                ),
                            );
                            if ui.add(InkButton::new("Remove")).clicked() {
                                remove = Some(i)
                            }
                        });
                        rows.push(row.response.rect);
                    });
                }
            });
        if let Some((i, y, drop)) = held {
            let before = rows.iter().filter(|r| r.center().y < y).count();
            let to = before.max(usize::from(t.inserts[0].instrument));
            if drop {
                let slot = t.inserts.remove(i);
                self.selection = if to > i { to - 1 } else { to };
                t.inserts.insert(self.selection, slot);
            } else {
                let edge = rows
                    .get(to)
                    .map_or(rows[rows.len() - 1].bottom() + 2., |r| r.top() - 2.);
                ui.painter()
                    .hline(rows[0].x_range(), edge, Stroke::new(2_f32, MINT));
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        if let Some(i) = reset {
            t.inserts[i].settings.clear();
        }
        if let Some(i) = down {
            t.inserts.swap(i, i + 1);
            self.selection = i + 1;
        }
        if let Some(i) = toggled {
            t.inserts[i].bypass ^= true;
            self.note = None;
        }
        if let Some(i) = up {
            t.inserts.swap(i - 1, i);
            self.selection = i - 1;
        }
        if let Some(i) = remove {
            t.inserts.remove(i);
            self.note = None;
            self.search.clear();
            return;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.set_min_height(33.);
            if ui
                .add_enabled(
                    t.inserts.len() < MAX_INSERTS
                        || t.inserts
                            .iter()
                            .any(|s| s.failed() || plugins::lookup(&s.uid).is_none()),
                    InkButton::new("+ Add plug-in"),
                )
                .clicked()
            {
                self.browsing = true;
                self.search.clear();
                self.note = None;
            }
            ui.add(input_box(
                TextEdit::singleline(&mut self.search)
                    .desired_width(242.)
                    .hint_text(RichText::new("Find a parameter").color(DIM)),
                true,
            ));
            if tab(ui, "Reset controls", false).clicked() {
                t.inserts[self.selection].settings.clear();
            }
        });
        self.sound(ui, t);
        let slots = t.inserts.len();
        let (track, lanes) = (t.id.0, t.automation.clone());
        let slot = &mut t.inserts[self.selection];
        let Some(entry) = plugins::lookup(&slot.uid) else {
            label(
                ui,
                "Add this plug-in from your computer to restore its settings, or bypass it.",
            );
            return;
        };
        if slot.failed() {
            ui.colored_label(
                AMBER,
                "Plug-in unavailable. Locate its bundle again or bypass it.",
            );
        }
        let filter = self.search.to_lowercase();
        let controls: Vec<_> = entry
            .controls
            .iter()
            .filter(|k| filter.is_empty() || k.name.to_lowercase().contains(&filter))
            .collect();
        if controls.is_empty() {
            label(ui, "No matching controls.");
            return;
        }
        ScrollArea::vertical()
            .id_salt(("controls", self.selection))
            .max_height((327. - slots as f32 * 33.).max(327. - RACK))
            .show_rows(ui, 28., controls.len(), |ui, rows| {
                for i in rows {
                    let k = controls[i];
                    ui.push_id(k.id, |ui| {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(201., 28.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_min_width(201.);
                                    ui.add(Label::new(k.name.as_str()).truncate())
                                        .on_hover_text(&k.name);
                                },
                            );
                            let target = AutomationTarget::Plugin(slot.id.into(), k.id);
                            let lane = lanes.read(target, live.beat);
                            let mut base = slot.shown(k.id).unwrap_or(k.initial) as f32;
                            let start = base;
                            let (rect, hit) =
                                ui.allocate_exact_size(vec2(220., 27.), Sense::click_and_drag());
                            let rail = rect.shrink2(vec2(8., 0.));
                            let zero = slot.rest(k.id).unwrap_or(k.initial) as f32;
                            let on = (Some(track), target);
                            let ask = live.run(on, &mut base, lane, |v, auto, link| {
                                let mut x = auto.unwrap_or(*v);
                                let locked = auto.is_some();
                                let ask =
                                    control_menu(&hit, &mut x, 0.0..=1., zero, Some(locked), link);
                                if locked {
                                    return ask.or(hit.clicked().then_some(Ask::Automation));
                                }
                                let next = travel(&hit, x, rail.left(), rail.width(), false, zero);
                                if next != *v {
                                    *v = if k.steps > 0 {
                                        (next * k.steps as f32).round() / k.steps as f32
                                    } else {
                                        next
                                    };
                                }
                                ask
                            });
                            if let Some(ask) = ask {
                                self.asked = Some((target, ask));
                            }
                            if base != start {
                                slot.set(k.id, f64::from(base));
                            }
                            let v = live.shown(on, base, lane);
                            slider_thumb(
                                ui.painter(),
                                rail,
                                v,
                                accent,
                                hit.dragged() || hit.has_focus(),
                                false,
                            );
                            hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
                                .on_hover_text(if lane.is_some() {
                                    "Automated · Click to edit this lane"
                                } else {
                                    "Drag to adjust · Shift for precision · double-click to reset"
                                });
                            label(ui, &format!("{:.1}%", v * 100.));
                        });
                    });
                }
            });
    }
}

impl Studio {
    pub(super) fn plugin_ui(&mut self, ctx: &Context) {
        self.channel_windows(ctx);
        self.plugin_windows(ctx);
        let rack = &mut self.inserts;
        let Some(id) = rack.channel else { return };
        let Some(index) = self
            .project
            .tracks
            .iter()
            .position(|t| t.channel_id() == id)
        else {
            rack.channel = None;
            return;
        };
        let live = self.live();
        let rack = &mut self.inserts;
        let t = &mut self.project.tracks[index];
        let ink = track_color(t, index);
        rack.poll(ctx, t);
        let mut open = true;
        let heading = format!("{}  /  VST 3", t.name.chars().take(22).collect::<String>());
        studio_window(ctx, &heading, &mut open, 522., |ui| {
            if t.inserts.is_empty() || rack.browsing {
                rack.browser(ui, t);
            } else {
                rack.rack(ui, t, ink, &live);
            }
            if let Some(note) = &rack.note {
                ui.add_space(4.);
                ui.colored_label(AMBER, note);
            }
        });
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            rack.channel = None;
            rack.stop();
        }
        if let Some(uid) = rack.presets.take() {
            self.library.show_presets(&uid);
        }
        let rack = &mut self.inserts;
        if let Some((target, ask)) = rack.asked.take() {
            self.asked(Some(index), target, ask);
        }
    }
}
