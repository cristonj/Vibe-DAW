//! Browse plugins and edit the insert rack for the selected track.

use super::*;
use crate::plugins::{self, Bends, Change, Editor, Entry, MAX_INSERTS, Slot};
use std::sync::Arc;

#[path = "instrument.rs"]
mod instrument;
mod slot_menu;
mod windows;
type Entries = Vec<Arc<Entry>>;
enum Loaded {
    Paths(Vec<PathBuf>),
    Classes(Entries),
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
    pub(crate) fn open(&mut self, t: &Track) {
        self.channel = Some(t.channel_id());
        self.selection = 0;
        self.browsing = t.inserts.is_empty();
        self.search.clear();
        self.note = None;
        self.choices.clear();
        self.busy = None;
    }

    fn work(&mut self, f: impl FnOnce() -> Result<Loaded> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.note = None;
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn poll(&mut self, ctx: &Context) {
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
        match result {
            Ok(Loaded::Paths(paths)) => {
                self.choices.clear();
                if paths.is_empty() {
                    self.note =
                        Some("No VST 3 bundles found. Choose a file or a custom folder.".into());
                }
                self.paths = paths;
            }
            Ok(Loaded::Classes(classes)) => {
                self.choices = classes;
                self.search.clear();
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
                if ui.add(InkButton::new("Choose file…")).clicked() {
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
                label(ui, "Checking plug-ins…");
            });
            return;
        }
        ui.add_space(4.);
        let mut selected = None;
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
                    label(ui, "Installed bundles");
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
            });
        ui.add_space(4.);
        vst_notice(ui);
        if let Some(path) = file {
            self.work(move || Ok(Loaded::Classes(plugins::inspect(&path)?)));
        }
        if let Some(entry) = selected
            && let Err(e) = self.select(t, entry)
        {
            self.note = Some(e.to_string());
        }
    }
    fn rack(&mut self, ui: &mut Ui, t: &mut Track, accent: Color32, live: &controllers::Live) {
        self.selection = self.selection.min(t.inserts.len() - 1);
        let mut reset = None;
        let mut down = None;
        let mut remove = None;
        let mut up = None;
        let mut toggled = None;
        for (i, s) in t.inserts.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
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
                        .add_sized(
                            [233., 27.],
                            InkButton::selectable(
                                self.selection == i,
                                RichText::new(name).color(c),
                            )
                            .truncate(),
                        )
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
                    if ui
                        .add_enabled(
                            i > 0 && !t.inserts[i - 1].instrument,
                            InkButton::new("Earlier"),
                        )
                        .on_hover_text("Move before the previous effect")
                        .clicked()
                    {
                        up = Some(i)
                    }
                    if ui.add(InkButton::new("Remove")).clicked() {
                        remove = Some(i)
                    }
                });
            });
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
            .max_height((327. - slots as f32 * 33.).max(80.))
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
        rack.poll(ctx);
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
