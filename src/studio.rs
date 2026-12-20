mod caption;
mod feedback;
pub(crate) mod ghost;
mod history;
mod inserts;
#[cfg(test)]
mod interaction;
mod link;
mod panes;
mod projects;
mod recent;
mod recording;
mod settings;
mod storage;
#[cfg(windows)]
mod windows_frame;
use eframe::egui;
pub(crate) use feedback::{SoundSettings, dial_sound, press_sound, toggle_sound};
mod tabs;
#[cfg(windows)]
mod taskbar;
mod thread_browser;
mod thread_store;
mod toolbar;
mod workspace;
use crate::skin::*;
use crate::{audio, files, midi, model::*, panel::Producer};
use anyhow::Result;
use eframe::egui::*;
use rfd::FileDialog;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

pub const BASE: Color32 = Color32::from_rgb(6, 7, 13);
pub const PANEL: Color32 = Color32::from_rgb(16, 18, 29);
pub const RAISED: Color32 = Color32::from_rgb(35, 39, 57);
pub const BORDER: Color32 = Color32::from_rgb(51, 57, 78);
pub const FG: Color32 = Color32::from_rgb(246, 248, 255);
pub const DIM: Color32 = Color32::from_rgb(174, 183, 210);
pub const VIOLET: Color32 = Color32::from_rgb(165, 103, 255);
/// The one interface accent. Neutral on purpose: color belongs to tracks, meters and the music.
pub const ACCENT: Color32 = Color32::from_rgb(232, 234, 240);
pub const MINT: Color32 = Color32::from_rgb(13, 235, 165);
pub const AMBER: Color32 = Color32::from_rgb(255, 161, 25);
pub const PINK: Color32 = Color32::from_rgb(255, 61, 147);
pub fn color(i: usize) -> Color32 {
    [
        VIOLET,
        MINT,
        AMBER,
        Color32::from_rgb(16, 193, 255),
        PINK,
        Color32::from_rgb(174, 245, 51),
    ][i % 6]
}
pub fn button(ui: &mut Ui, label: &str, accent: Color32) -> Response {
    ui.add(
        InkButton::new(RichText::new(label).size(13.).strong().color(BASE))
            .fill(accent)
            .corner_radius(5.),
    )
}
pub fn tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let ink = if active { FG } else { DIM };
    let text = ui.painter().layout_no_wrap(label.into(), bold(13.), ink);
    let width = text.size().x + 2. * ui.spacing().button_padding.x;
    let (r, hit) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
    let p = ui.painter();
    let face = quiet_face(p, r, &hit, active);
    // A common cap line keeps the other letters level when a tab has descenders.
    let cap = p.layout_no_wrap("H".into(), bold(13.), ink);
    let mut origin = ink_origin(&text, face.center(), Align::Center);
    origin.y = face.center().y - cap.mesh_bounds.center().y;
    p.galley(origin, text, ink);
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, label)
    });
    hit.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn frame(fill: Color32, x: i8, y: i8) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(x, y))
}
pub fn text(
    p: &Painter,
    pos: Pos2,
    align: Align2,
    label: impl ToString,
    size: f32,
    color: Color32,
) {
    let font = FontId::proportional(size);
    if align.y() == Align::Center {
        let g = p.layout_no_wrap(label.to_string(), font, color);
        p.galley(ink_origin(&g, pos, align.x()), g, color);
    } else {
        p.text(pos, align, label, font, color);
    }
}
pub fn line(p: &Painter, a: Pos2, b: Pos2, col: Color32) {
    p.line_segment([a, b], Stroke::new(1.0_f32, col));
}
pub fn label(ui: &mut Ui, s: &str) {
    let text = RichText::new(s).size(12.).color(DIM);
    if ui.layout().horizontal_justify() {
        // Menu rows stretch to the popup width. Paragraphs need a ragged right edge.
        ui.with_layout(Layout::top_down(Align::Min), |ui| ui.label(text));
    } else {
        ui.label(text);
    }
}
pub fn field(ui: &mut Ui, value: &mut String, width: f32, limit: usize) -> Response {
    aligned_field(ui, value, width, limit, Align::Min)
}

pub fn aligned_field(
    ui: &mut Ui,
    value: &mut String,
    width: f32,
    limit: usize,
    align: Align,
) -> Response {
    let font = bold(14.);
    let id = ui.next_auto_id();
    let editing = ui.memory(|m| m.has_focus(id));
    let response = ui
        .scope(|ui| {
            if !editing {
                ui.set_opacity(0.);
            }
            ui.add(
                TextEdit::singleline(value)
                    .id(id)
                    .desired_width(width)
                    .char_limit(limit)
                    .text_color(FG)
                    .horizontal_align(align)
                    .vertical_align(Align::Center)
                    .font(font.clone())
                    .margin(Margin {
                        left: 7,
                        right: 7,
                        top: 3,
                        bottom: 5,
                    }),
            )
        })
        .inner;
    if !editing {
        let p = ui.painter();
        let face = response.rect;
        p.rect_filled(face, 5., BASE);
        if !value.is_empty() {
            let mut job = text::LayoutJob::simple_singleline(value.clone(), font, FG);
            job.wrap = text::TextWrapping::truncate_at_width((face.width() - 14.).max(1.));
            let g = p.layout_job(job);
            let at = if align == Align::Center {
                face.center()
            } else {
                face.left_center() + vec2(7., 0.)
            };
            p.galley(ink_origin(&g, at, align), g, FG);
        }
    }
    ui.painter().rect_stroke(
        response.rect,
        5.,
        Stroke::new(
            1.0_f32,
            if response.hovered() || response.has_focus() {
                ACCENT
            } else {
                BORDER
            },
        ),
        StrokeKind::Inside,
    );
    response
}
/// Fixed studio dialogs use a real title row. The visible type and close glyph
/// share one midline, independent of the font's leading or the body layout.
fn studio_window(
    ctx: &Context,
    name: &str,
    open: &mut bool,
    width: f32,
    content: impl FnOnce(&mut Ui),
) {
    let mut dismiss = false;
    Window::new(name)
        .open(open)
        .frame(Frame::window(&ctx.style()).inner_margin(Margin {
            left: 14,
            right: 14,
            top: 0,
            bottom: 11,
        }))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(width);
            let (header, _) = ui.allocate_exact_size(vec2(width, 48.), Sense::hover());
            let close =
                Rect::from_center_size(header.right_center() - vec2(9., 0.), vec2(30., 30.));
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

fn theme(ctx: &Context) {
    // The native theme arrives on the first input pass, after initialization.
    // Keep widget styles in the same palette as the painted instrument panels.
    ctx.set_theme(Theme::Dark);
    install_fonts(ctx);
    let mut v = Visuals::dark();
    v.disabled_alpha = 0.46;
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = BASE;
    v.faint_bg_color = BASE;
    v.override_text_color = Some(FG);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke.color = FG;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.open.weak_bg_fill = RAISED;
    v.widgets.inactive.fg_stroke.color = FG;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 55, 68);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(96, 101, 120));
    v.widgets.active.weak_bg_fill = Color32::from_rgb(62, 66, 82);
    v.selection.bg_fill = Color32::from_rgb(70, 76, 96);
    v.selection.stroke.color = FG;
    v.hyperlink_color = ACCENT;
    v.slider_trailing_fill = true;
    for style in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        style.corner_radius = CornerRadius::same(5);
        style.expansion = 0.;
    }
    v.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(5., 6.);
        s.spacing.button_padding = vec2(9., 5.);
        s.spacing.interact_size.y = 27.;
        s.spacing.slider_width = 106.;
        s.animation_time = 0.10;
        s.drag_value_text_style = TextStyle::Button;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles.insert(TextStyle::Button, bold(13.));
    })
}
#[test]
fn studio_palette_survives_a_light_desktop_and_theme_changes() {
    let ctx = Context::default();
    theme(&ctx);
    for appearance in [Theme::Light, Theme::Dark, Theme::Light] {
        let _ = ctx.run(
            RawInput {
                system_theme: Some(appearance),
                ..Default::default()
            },
            |ctx| {
                let style = ctx.style();
                assert_eq!(style.visuals.extreme_bg_color, BASE);
                assert_eq!(style.visuals.widgets.inactive.weak_bg_fill, RAISED);
                assert_eq!(style.visuals.override_text_color, Some(FG));
                assert_eq!(style.text_styles[&TextStyle::Button], bold(13.));
            },
        );
    }
}
#[derive(Clone, Copy, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Dock {
    Editor,
    Mixer,
    Automation,
    Cues,
}
#[derive(Clone, Copy)]
pub enum Action {
    New,
    SwitchProject(usize),
    CloseProject,
    NewThread(usize),
    Thread(usize, u64),
    StopThread(usize, u64),
    Fork,
    ForkResult,
    Demo,
    OpenCloud,
    Open,
    Save,
    SaveAs,
    Import,
    Wav,
    Midi,
    Undo,
    Revert(u64),
    Redo,
    Close,
}
pub(crate) enum ProducerSettings {
    Account,
}

pub struct Studio {
    pub(crate) ghost: ghost::Ghost,
    workspace: workspace::Workspace,
    pub project: Project,
    baseline: Option<Project>,
    path: Option<PathBuf>,
    dirty: bool,
    pub(crate) history: History,
    action: Option<Action>,
    pending: Option<Action>,
    closing: bool,
    player: Option<audio::Player>,
    playing: bool,
    pub beat: f32,
    pub scrubbing: Option<f32>,
    peak: f32,
    pub status: String,
    last_status: String,
    status_until: Option<std::time::Instant>,
    pub error: Option<String>,
    file_job: Option<storage::FileJob>,
    projects: projects::Projects,
    stems: Option<audio::Stems>,
    stem_options: audio::Stems,
    exporting: Option<Receiver<Result<String>>>,
    pub track: usize,
    pub clip: Option<usize>,
    pub notes_selected: std::collections::BTreeSet<usize>,
    pub clips_selected: std::collections::BTreeSet<(usize, usize)>,
    pub note: Option<usize>,
    pub dock: Dock,
    pub(crate) panes: panes::Panes,
    pub lane: crate::automation::LaneEditor,
    recording: recording::Recorder,
    pub(crate) inserts: inserts::Inserts,
    pub snap: f32,
    pub zoom: f32,
    pub pitch_top: i32,
    pub velocity: f32,
    pub length: f32,
    pub drag: Option<(f32, f32, u8)>,
    pub selected_cue: usize,
    pub producer: Producer,
    pub show_producer: bool,
    pub producer_left: bool,
    settings_open: bool,
    pub(crate) producer_settings: Option<ProducerSettings>,
    credits: bool,
    sounds: feedback::Sounds,
    pub focus_prompt: bool,
    pub levels: [f32; MAX_TRACKS],
    pub auditioning: bool,
    pub roll_focus: bool,
    pub drum_lanes: Vec<(u8, String)>,
    pub levels_master: f32,
    dropped: Option<PathBuf>,
    capture: Option<PathBuf>,
    frames: u32,
    wordmark: Wordmark,
    integrated_header: bool,
    #[cfg(windows)]
    pin: taskbar::Pin,
}
impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme(&cc.egui_ctx);
        let capture = std::env::var_os("VIBE_SCREENSHOT").map(PathBuf::from);
        let demo = Project::demo();
        let mut s = Self {
            workspace: workspace::Workspace::new(capture.is_some()),
            project: demo.clone(),
            baseline: Some(demo),
            path: None,
            dirty: false,
            history: History::default(),
            ghost: Default::default(),
            action: None,
            pending: None,
            closing: false,
            player: None,
            playing: false,
            beat: 0.,
            scrubbing: None,
            peak: 0.,
            status: String::new(),
            last_status: String::new(),
            status_until: None,
            error: None,
            file_job: None,
            projects: projects::Projects::new(capture.is_some()),
            stems: None,
            stem_options: Default::default(),
            exporting: None,
            track: 0,
            clip: Some(0),
            notes_selected: Default::default(),
            clips_selected: Default::default(),
            note: None,
            dock: Dock::Mixer,
            panes: panes::Panes::default(),
            lane: Default::default(),
            recording: Default::default(),
            inserts: Default::default(),
            snap: 0.25,
            zoom: 1.,
            pitch_top: 65,
            velocity: 0.76,
            length: 0.5,
            drag: None,
            selected_cue: 0,
            producer: if capture.is_none() && !cfg!(test) {
                Producer::restore()
            } else {
                Producer::default()
            },
            show_producer: true,
            producer_left: false,
            settings_open: false,
            producer_settings: None,
            credits: false,
            sounds: feedback::Sounds::default(),
            focus_prompt: false,
            levels: [0.; MAX_TRACKS],
            auditioning: false,
            roll_focus: true,
            drum_lanes: vec![],
            levels_master: 0.,
            dropped: None,
            wordmark: Wordmark::new(&cc.egui_ctx, capture.is_some()),
            #[cfg(windows)]
            integrated_header: windows_frame::install(cc),
            #[cfg(not(windows))]
            integrated_header: cfg!(any(target_os = "macos", target_os = "linux")),
            #[cfg(windows)]
            pin: taskbar::Pin::new(
                capture.is_none()
                    && std::env::args_os()
                        .nth(1)
                        .is_some_and(|arg| arg == "--pin-to-taskbar"),
            ),
            capture,
            frames: 0,
        };
        if s.capture.is_some() {
            // Save menus in their settled state even on high-refresh displays.
            cc.egui_ctx.style_mut(|style| style.animation_time = 0.);
            match std::env::var("VIBE_VIEW").as_deref() {
                Ok("producer") => s.producer.example(),
                Ok("auto") => s.producer.example_auto(),
                Ok("busy") => s.producer.example_busy(),
                Ok("threads") | Ok("tabs") => {
                    s.producer.example_threads();
                    s.workspace_action(Action::New);
                    s.project.name = "Last Light".into();
                    s.producer.example_busy();
                    s.workspace_action(Action::New);
                    s.project.name = "Sunday on tape".into();
                    s.producer.example();
                    s.producer.example_title("Tape delay on the Rhodes");
                    s.switch_project(0);
                    if std::env::var("VIBE_VIEW").as_deref() == Ok("threads") {
                        s.open_threads();
                        s.workspace.focus_search = false;
                    }
                }
                Ok("projects") => s.projects.open = true,
                Ok("cloud") => s.projects.example(),
                Ok("sounds") => s.sounds.open = true,
                Ok("settings") => s.settings_open = true,
                Ok("folded") => {
                    s.panes.collapsed = true;
                    s.panes.tracks_hidden = true;
                }
                Ok("narrow") => {
                    s.panes.track_width = Some(152.);
                    s.project.tracks[0].mute = true;
                    s.project.tracks[1].solo = true;
                }
                Ok("record") => s.recording.example(),
                Ok("plugins") => s.inserts.open(&s.project.tracks[0]),
                Ok("automation") => {
                    s.automation_example();
                    s.baseline = Some(s.project.clone());
                }
                Ok("roll") => {
                    let keys = &mut s.project.tracks[0].clips[0];
                    keys.notes.clear();
                    // A two-bar broken Fm9, with a softer answer in the second bar.
                    for (step, pitch, length, velocity) in [
                        (0, 53, 6, 0.8),
                        (2, 60, 5, 0.65),
                        (4, 63, 4, 0.74),
                        (6, 65, 3, 0.84),
                        (9, 63, 2, 0.52),
                        (11, 60, 4, 0.66),
                        (14, 56, 3, 0.52),
                        (16, 53, 7, 0.76),
                        (18, 56, 5, 0.54),
                        (20, 60, 4, 0.72),
                        (23, 63, 3, 0.78),
                        (24, 65, 3, 0.68),
                        (27, 60, 3, 0.58),
                        (30, 55, 2, 0.53),
                    ] {
                        keys.add(pitch, step as f32 * 0.25, length as f32 * 0.25, velocity);
                    }
                    s.select(0, Some(0));
                    s.pitch_top = 65;
                    s.dock = Dock::Editor
                }
                Ok("drums") => {
                    s.select(2, Some(2));
                    s.dock = Dock::Editor
                }
                Ok("cues") => s.dock = Dock::Cues,
                Ok("lyrics") => {
                    s.dock = Dock::Cues;
                    s.selected_cue = 1;
                    s.project.cues[1].lyric = true;
                    s.project.cues[1].text="One more side\nLet the needle find the groove\nYour shoes are by the door\nBut they’re still keeping time".into();
                    s.baseline = Some(s.project.clone());
                }
                _ => {}
            }
        }
        s.apply_prefs();
        let reopen = (s.capture.is_none() && s.producer.studio_prefs().reopen_last)
            .then(|| s.projects.recent.paths().first().cloned())
            .flatten()
            .filter(|p| p.is_file());
        s.start_workspace(
            std::env::args_os()
                .nth(1)
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or(reopen),
        );
        s
    }
    fn editor_selection(&self) -> EditorSelection {
        EditorSelection {
            primary: self.selection(),
            notes: self.notes_selected.clone(),
            clips: self.clips_selected.clone(),
        }
    }
    fn selection(&self) -> Selection {
        Selection {
            track: self.track,
            clip: self.clip,
            note: self.note,
        }
    }
    pub fn select(&mut self, track: usize, clip: Option<usize>) {
        self.ghost.invalidate();
        self.roll_focus = true;
        self.drum_lanes.clear();
        self.track = track.min(self.project.tracks.len().saturating_sub(1));
        self.clip = clip.filter(|&i| {
            self.project
                .tracks
                .get(self.track)
                .is_some_and(|t| i < t.clips.len())
        });
        self.notes_selected.clear();
        self.clips_selected.clear();
        self.note = None;
        self.drag = None;
        if let Some(c) = self.selected() {
            let high = c.notes.iter().map(|n| n.pitch).max().unwrap_or(65) as i32;
            self.pitch_top = (high + 2).clamp(13, 127)
        }
    }
    pub fn selected(&self) -> Option<&Clip> {
        self.project.tracks.get(self.track)?.clips.get(self.clip?)
    }
    pub fn selected_mut(&mut self) -> Option<&mut Clip> {
        self.project
            .tracks
            .get_mut(self.track)?
            .clips
            .get_mut(self.clip?)
    }
    fn repair_selection(&mut self) {
        let len = self.selected().map_or(0, |c| c.notes.len());
        self.notes_selected.retain(|&i| i < len);
        if self.note.is_none_or(|i| !self.notes_selected.contains(&i)) {
            self.notes_selected.clear();
        }
        self.clips_selected.retain(|&(i, j)| {
            self.project
                .tracks
                .get(i)
                .is_some_and(|t| j < t.clips.len())
        });
        if self
            .clip
            .is_none_or(|j| !self.clips_selected.contains(&(self.track, j)))
        {
            self.clips_selected.clear();
        }
        self.track = self.track.min(self.project.tracks.len().saturating_sub(1));
        if self.selected().is_none() {
            self.clip = self
                .project
                .tracks
                .get(self.track)
                .filter(|t| !t.clips.is_empty())
                .map(|_| 0)
        }
        if self
            .note
            .is_some_and(|n| self.selected().is_none_or(|c| n >= c.notes.len()))
        {
            self.note = None
        }
        self.selected_cue = self
            .selected_cue
            .min(self.project.cues.len().saturating_sub(1));
    }
    fn sync(&self) {
        if let Some(player) = &self.player {
            if self.auditioning
                && let Some(p) = self.producer.preview()
            {
                let mut p = p.clone();
                p.repeat = false;
                player.update(&p, self.beat, self.playing)
            } else {
                player.update(&self.project, self.beat, self.playing)
            }
        }
    }
    pub fn cursor_beat(&self) -> f32 {
        self.scrubbing.unwrap_or(self.beat)
    }
    pub fn seek(&mut self, beat: f32) {
        self.scrubbing = None;
        self.beat = beat.clamp(0., MAX_BEATS);
        if self.playing
            && let Some(player) = &self.player
        {
            if self.auditioning
                && let Some(p) = self.producer.preview()
            {
                let mut song = p.clone();
                song.repeat = false;
                player.refresh(&song, self.beat, true);
            } else {
                player.refresh(&self.project, self.beat, true);
            }
        } else {
            self.sync()
        }
    }
    fn open_player(&mut self) {
        if self.player.is_none() {
            match audio::Player::open() {
                Ok(p) => self.player = Some(p),
                Err(e) => {
                    self.error = Some(format!(
                        "Cannot play · {e}. Check your system audio output and try again."
                    ));
                }
            }
        }
    }
    pub fn audition_note(&mut self, pitch: u8, velocity: f32) {
        if self.playing || self.auditioning {
            return;
        }
        self.open_player();
        if let Some(player) = &self.player
            && let Some(source) = self.project.tracks.get(self.track)
        {
            player.update(
                &Self::note_preview(source, pitch, velocity, self.project.master_db),
                0.,
                true,
            )
        }
    }
    fn note_preview(source: &Track, pitch: u8, velocity: f32, master_db: f32) -> Project {
        let mut t = Track::new("", source.sound);
        t.inserts = source.inserts.clone();
        t.cutoff = source.cutoff;
        t.drive = source.drive;
        t.volume_db = source.volume_db;
        t.pan = source.pan;
        let mut c = Clip::new("", 0., 1.);
        c.add(pitch, 0., 0.65, velocity);
        t.clips.push(c);
        Project {
            tracks: vec![t],
            bpm: 120.,
            master_db,
            ..Project::default()
        }
    }
    pub fn preview_changes(&mut self, listen: bool) {
        if listen {
            self.open_player();
            if self.player.is_none() {
                return;
            }
            self.beat = self.producer.first_change(&self.project).unwrap_or(
                if self.beat < self.project.beats() {
                    self.beat
                } else {
                    0.
                },
            );
        }
        self.auditioning = listen;
        self.playing = listen;
        self.sync();
    }
    fn play(&mut self) {
        self.open_player();
        if self.player.is_none() {
            return;
        }
        if !self.playing && self.beat >= self.project.beats() && !self.auditioning {
            self.beat = if self.project.repeat {
                self.project.loop_start
            } else {
                0.
            }
        }
        self.playing = !self.playing;
        if !self.playing
            && self
                .project
                .meter
                .bar_start(self.project.meter.bar_at(self.beat))
                == self.beat
        {
            self.ghost.arrange(self.beat, None, true);
        }
        self.peak = 0.;
        self.sync();
    }
    fn stop(&mut self) {
        self.auditioning = false;
        self.playing = false;
        self.levels.fill(0.);
        self.peak = 0.;
        self.seek(if self.project.repeat {
            self.project.loop_start
        } else {
            0.
        })
    }
    #[cfg(test)]
    fn reset(&mut self, p: Project, path: Option<PathBuf>) {
        self.project = p;
        self.baseline = Some(self.project.clone());
        self.path = path;
        self.projects.unlink();
        self.dirty = false;
        self.history = History::default();
        self.selected_cue = 0;
        self.producer.clear_project();
        self.select(0, None);
        self.repair_selection();
        self.select(self.track, self.clip);
        self.dock = Dock::Editor;
        self.zoom = 1.;
        self.lane = Default::default();
        self.inserts = Default::default();
        self.stop();
        self.status.clear();
    }
    fn changed(&mut self) {
        self.projects.edited();
        self.repair_selection();
        self.dirty = self.baseline.as_ref() != Some(&self.project);
        if self.producer.invalidate() {
            if self.auditioning {
                self.preview_changes(false)
            }
            self.status = "Project changed · earlier Producer edits stay separate".into()
        }
        if self.playing
            && let Some(player) = &self.player
        {
            player.refresh(&self.project, self.beat, false)
        }
    }
    pub fn queue(&mut self, a: Action) {
        self.action = Some(a)
    }
    fn perform(&mut self, a: Action) -> Result<()> {
        match a {
            Action::Revert(id) => {
                if let Some(h) = self.history.versions.turn(id) {
                    self.history.versions.restore(h)
                }
            }
            Action::Undo | Action::Redo => {
                let focus = self.editor_selection();
                let old = self.project.clone();
                self.history.versions.flush();
                if let Some(back) =
                    self.history
                        .step(&mut self.project, focus, matches!(a, Action::Redo))
                {
                    self.history.versions.edit(&old, &self.project, None);
                    self.select(back.primary.track, back.primary.clip);
                    self.note = back.primary.note;
                    self.notes_selected = back.notes;
                    self.clips_selected = back.clips;
                    self.changed()
                }
            }
            Action::OpenCloud => self.open_received()?,
            Action::Open if self.dropped.is_some() => {
                let file = self.dropped.take().unwrap();
                self.open(&file)
            }
            Action::Open => {
                if let Some(path) = FileDialog::new()
                    .add_filter("Vibe project", &["vibe"])
                    .pick_file()
                {
                    self.open(&path)
                }
            }
            Action::New
            | Action::SwitchProject(_)
            | Action::CloseProject
            | Action::Thread(..)
            | Action::NewThread(_)
            | Action::StopThread(..)
            | Action::Demo
            | Action::Fork
            | Action::ForkResult => self.workspace_action(a),
            Action::Save | Action::SaveAs => {
                self.save(matches!(a, Action::SaveAs), None);
            }
            Action::Import => {
                if let Some(path) = FileDialog::new()
                    .add_filter(
                        "Audio or MIDI",
                        &["wav", "flac", "mp3", "ogg", "m4a", "mid", "midi"],
                    )
                    .pick_file()
                {
                    self.import(&path)?
                }
            }
            Action::Wav => {
                if self.exporting.is_none()
                    && let Some(path) = dialog("Stereo mix", "wav", &self.project.name)
                {
                    let p = self.project.clone();
                    let (tx, rx) = mpsc::channel();
                    self.exporting = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(
                            audio::export(&p, &path)
                                .map(|_| format!("Exported · {}", path.display())),
                        );
                    });
                }
            }
            Action::Midi => {
                if let Some(path) = dialog("MIDI", "mid", &self.project.name) {
                    midi::export(&self.project, &path)?;
                    self.status = format!("Exported · {}", path.display())
                }
            }
            Action::Close => self.closing = true,
        }
        Ok(())
    }
    fn shortcuts(&mut self, ctx: &Context) {
        if self.recording.open
            || self.projects.open
            || self.pending.is_some()
            || self.error.is_some()
            || self.file_job.as_ref().is_some_and(|j| j.reading)
        {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.settings_open = !self.settings_open;
            return;
        }
        if self.settings_open {
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                self.settings_open = false;
            }
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::H)) {
            self.history.versions.open ^= true;
            self.history.versions.flush();
            return;
        }
        if self.history.versions.open
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.history.versions.open = false;
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
            self.toggle_sidebar();
            return;
        }
        if self.workspace_keys(ctx) {
            return;
        }
        let pressed = |k| ctx.input(|i| i.key_pressed(k));
        if ctx.wants_keyboard_input()
            && !ctx
                .input(|i| i.modifiers.command && (i.key_pressed(Key::S) || i.key_pressed(Key::K)))
        {
            return;
        }
        if self.selection_keys(ctx) {
            return;
        }
        if ctx.input(|i| i.modifiers.command) {
            let shift = ctx.input(|i| i.modifiers.shift);
            if shift && pressed(Key::O) {
                self.projects.open = true;
                return;
            }
            for (key, a) in [
                (Key::N, Action::New),
                (Key::O, Action::Open),
                (Key::S, if shift { Action::SaveAs } else { Action::Save }),
                (Key::Z, if shift { Action::Redo } else { Action::Undo }),
                (Key::Y, Action::Redo),
                (Key::I, Action::Import),
                (Key::E, Action::Wav),
            ] {
                if pressed(key) {
                    self.queue(a)
                }
            }
            if pressed(Key::K) {
                self.show_producer = true;
                self.focus_prompt = true
            }
            if pressed(Key::D) {
                self.duplicate()
            }
        } else {
            if pressed(Key::Space) {
                self.play()
            }
            if pressed(Key::Home) {
                self.stop()
            }
            if pressed(Key::Delete) || (cfg!(target_os = "macos") && pressed(Key::Backspace)) {
                self.delete_selection()
            }
        }
    }
    fn dialogs(&mut self, ctx: &Context) {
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
    fn show_footer(&mut self, ctx: &Context) -> bool {
        if self.status != self.last_status {
            self.last_status.clone_from(&self.status);
            self.status_until = (!self.status.is_empty())
                .then(|| std::time::Instant::now() + Duration::from_secs(5));
        }
        if let Some(deadline) = self.status_until {
            if let Some(wait) = deadline.checked_duration_since(std::time::Instant::now()) {
                ctx.request_repaint_after(wait);
            } else {
                self.status_until = None;
            }
        }
        self.status_until.is_some()
            || self.projects.saving()
            || self.file_job.is_some()
            || self.exporting.is_some()
            || self.playing
            || !self.project.tracks.is_empty()
    }
    fn footer(&mut self, ui: &mut Ui) {
        fn readout(
            ui: &mut Ui,
            value: String,
            font: FontId,
            color: Color32,
            width: Option<f32>,
        ) -> Response {
            let mut job = text::LayoutJob::simple_singleline(value, font, color);
            if let Some(w) = width {
                job.wrap = text::TextWrapping::truncate_at_width(w);
            }
            let g = ui.painter().layout_job(job);
            let (r, hit) =
                ui.allocate_exact_size(vec2(width.unwrap_or(g.size().x), 20.), Sense::hover());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), g.text()));
            if g.mesh_bounds.is_positive() {
                let (at, align) = if width.is_some() {
                    (r.left_center(), Align::Min)
                } else {
                    (r.center(), Align::Center)
                };
                ui.painter().galley(ink_origin(&g, at, align), g, color);
            }
            hit
        }
        let mono = FontId::monospace(12.);
        let body = FontId::proportional(12.);
        let duration = |beat: f32| {
            let ms = (beat * 60_000. / self.project.bpm).round() as u64;
            format!(
                "{:02}:{:02}.{:01}",
                ms / 60000,
                ms / 1000 % 60,
                ms / 100 % 10
            )
        };
        ui.horizontal_centered(|ui| {
            // Align the slash independently. Its descender changes a combined run's bounds.
            let clock = if self.playing { MINT } else { FG };
            ui.spacing_mut().item_spacing.x = 6.;
            readout(
                ui,
                duration(self.scrubbing.unwrap_or(self.beat)),
                mono.clone(),
                clock,
                None,
            );
            readout(ui, "/".into(), mono.clone(), DIM, None);
            readout(ui, duration(self.project.beats()), mono.clone(), DIM, None);
            ui.spacing_mut().item_spacing.x = 10.;
            ui.separator();
            let state = if self.projects.saving() {
                "Saving to cloud…"
            } else if self.projects.awaiting_link() || self.projects.blocked() {
                "Local · Sync paused"
            } else if self.dirty && self.autosaving() {
                "Saving…"
            } else if self.dirty {
                "Unsaved changes"
            } else if self.projects.linked() {
                "Saved to cloud"
            } else if self.path.is_some() {
                "Saved"
            } else if self.autosaving() || self.capture.is_some() {
                "Autosave on"
            } else {
                "Unsaved project"
            };
            readout(
                ui,
                state.into(),
                body.clone(),
                if self.dirty { AMBER } else { DIM },
                None,
            );
            ui.separator();
            let text = if let Some(job) = &self.file_job {
                job.label.to_owned()
            } else if self.exporting.is_some() {
                "Rendering WAV…".to_owned()
            } else if let Some((track, slot)) = self.project.tracks.iter().find_map(|track| {
                track
                    .inserts
                    .iter()
                    .find(|s| !s.bypass && s.failed())
                    .map(|s| (track, s))
            }) {
                format!("{} muted · Check {} in Mixer → VST3", track.name, slot.name)
            } else if self.status_until.is_some() {
                self.status.clone()
            } else if let Some(t) = self.project.tracks.get(self.track) {
                if let Some(c) = self.clip.and_then(|i| t.clips.get(i)) {
                    format!(
                        "{}   /   {}   ·   {:.2} bars",
                        t.name,
                        c.name,
                        self.project.meter.bars_between(c.start, c.end())
                    )
                } else {
                    format!("{}   ·   {} clips", t.name, t.clips.len())
                }
            } else {
                String::new()
            };
            let missed = if self.playing {
                self.player.as_ref().map_or(0, |p| p.missed_frames())
            } else {
                0
            };
            let available = (ui.available_width() - if missed > 0 { 390. } else { 224. }).max(32.);
            readout(ui, text.clone(), body.clone(), DIM, Some(available)).on_hover_text(text);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(90., 6.), Sense::hover());
                let db = 20. * self.peak.max(0.000001).log10();
                let frac = ((db + 60.) / 60.).clamp(0., 1.);
                ui.painter().rect_filled(r, 2., RAISED);
                if frac > 0. {
                    ui.painter().rect_filled(
                        Rect::from_min_size(r.min, vec2(r.width() * frac, 6.)),
                        2.,
                        if db > -1. { AMBER } else { MINT },
                    );
                }
                let meter = if db > -60. {
                    format!("{db:.1} dBFS")
                } else {
                    "— dBFS".into()
                };
                readout(ui, meter, mono, DIM, None);
                if missed != 0 {
                    readout(ui, format!("{missed} missed frames"), body, AMBER, None)
                        .on_hover_text("Audio ran short during this playback.");
                }
            });
        });
    }
    fn poll(&mut self, ctx: &Context) {
        #[cfg(windows)]
        self.pin.poll(ctx, &mut self.status);
        self.poll_files(ctx);
        self.poll_projects(ctx);
        self.history.versions.bind(ctx, self.path.as_deref());
        self.thread_tick(ctx);
        let ready = self.file_job.is_none()
            && !self.recording.open
            && !self.auditioning
            && self.pending.is_none()
            && !self.projects.saving()
            && !ctx.input(|i| i.pointer.primary_down());
        match self.history.versions.poll(ctx, ready) {
            Ok(Some(p)) => {
                self.history
                    .versions
                    .edit(&self.project, &p, Some("restore"));
                let focus = self.editor_selection();
                self.history
                    .record(std::mem::replace(&mut self.project, p), focus, false);
                self.select(0, None);
                self.changed();
                self.status = shortcut!("Restored checkpoint · ", "Z", " to undo").into()
            }
            Err(e) => self.status = format!("History · {e:#}"),
            Ok(None) => {}
        }
        if !self.playing {
            self.levels.fill(0.);
            self.levels_master = 0.
        }
        if let Some(job) = &self.stems {
            egui::Window::new("Exporting stems")
                .collapsible(false)
                .show(ctx, |ui| {
                    use std::sync::atomic::Ordering::Relaxed;
                    ui.add(
                        egui::ProgressBar::new(job.progress.load(Relaxed) as f32 / 100.)
                            .show_percentage(),
                    );
                    if ui.button("Cancel").clicked() {
                        job.cancel.store(true, Relaxed);
                    }
                });
        }
        if let Some(rx) = &self.exporting {
            ctx.request_repaint_after(Duration::from_millis(100));
            if let Ok(result) = rx.try_recv() {
                self.stems = None;
                self.exporting = None;
                match result {
                    Ok(s) => self.status = s,
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
        }
        if self.playing
            && let Some(p) = &self.player
        {
            let (beat, peak, ended, failed) = p.status();
            self.beat = beat;
            // Release is time-based so a faster monitor does not shorten the meter tail.
            let release = (-7.67 * ctx.input(|i| i.unstable_dt).clamp(0., 0.25)).exp();
            self.peak = peak.max(self.peak * release);
            self.levels_master = self.peak;
            for (l, n) in self.levels.iter_mut().zip(p.levels()) {
                *l = n.max(*l * release)
            }
            if failed {
                self.player = None;
                self.stop();
                self.error = Some("Audio device disconnected. Press Play to reconnect.".into())
            } else if ended {
                self.stop()
            }
            ctx.request_repaint();
        }
    }
    pub(crate) fn capture_target(&self, name: &str) -> bool {
        self.capture.is_some()
            && self.frames == 2
            && std::env::var("VIBE_MENU").as_deref() == Ok(name)
    }
    fn capture(&mut self, ctx: &Context) {
        let Some(path) = &self.capture else { return };
        // Only a live viewport has the native device scale. Keep the OS setting untouched.
        if self.frames == 0
            && let Ok(scale) = std::env::var("VIBE_CAPTURE_SCALE")
            && let Ok(scale) = scale.parse::<f32>()
            && (0.75..=2.).contains(&scale)
        {
            ctx.set_pixels_per_point(scale);
        }
        self.frames += 1;
        ctx.request_repaint();
        if self.frames == 8 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
        }
        ctx.input(|i| {
            for event in &i.events {
                if let Event::Screenshot { image, .. } = event {
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    image::save_buffer(
                        path,
                        &rgba,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .expect("save screenshot");
                    self.closing = true;
                }
            }
        });
    }
}
fn dialog(title: &str, ext: &str, name: &str) -> Option<PathBuf> {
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
#[test]
fn note_preview_preserves_ghost_and_accent_velocities() {
    let kit = Track::new("Kit", Sound::Drums);
    let peak = |velocity| {
        let p = Studio::note_preview(&kit, 38, velocity, 0.);
        let mut r = audio::Renderer::new(&p, 48000, false);
        (0..5000)
            .map(|_| r.next().unwrap()[0].abs())
            .fold(0_f32, f32::max)
    };
    let ghost = peak(0.22);
    assert!(ghost > 0. && peak(0.9) > 3.5 * ghost);
}
#[test]
fn selecting_a_short_imported_note_never_changes_it_or_records_undo() {
    let ctx = Context::default();
    let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut frame = eframe::Frame::_new_kittest();
    studio.project.tracks[0].clips[0].notes[0].duration = 0.005;
    let before = studio.project.clone();
    studio.baseline = Some(before.clone());
    studio.dock = Dock::Editor;
    studio.note = Some(0);
    for _ in 0..3 {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut studio, ctx, &mut frame),
        );
    }
    assert!(studio.project == before);
    assert!(!studio.history.can_undo());
    assert!(!studio.dirty);
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.loading_workspace(ctx) {
            return;
        }
        self.poll(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            if self.recording.open {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            } else if self.autosaving()
                || self.closing_work(true)
                || self.exporting.is_some()
                || self.file_job.is_some()
                || self.projects.saving()
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.queue(Action::Close)
            } else {
                self.closing = true
            }
        }
        let dock = self.dock;
        let before = self.project.clone();
        let focus = self.editor_selection();
        // No hashing draft text on playback-only frames.
        let thread_stamp = (self.show_producer && ctx.input(|i| !i.events.is_empty()))
            .then(|| self.producer.stamp());
        self.ghost_keys(ctx);
        self.shortcuts(ctx);
        TopBottomPanel::top("header")
            .exact_height(60.)
            .frame(frame(PANEL, 14, 0))
            .show(ctx, |ui| self.toolbar(ui));
        self.project_strip(ctx);
        if self.show_footer(ctx) {
            TopBottomPanel::bottom("footer")
                .exact_height(31.)
                .frame(frame(BASE, 14, 2))
                .show(ctx, |ui| self.footer(ui));
        }
        if self.show_producer {
            let width = (ctx.screen_rect().width() * 0.247).clamp(288., 400.);
            let side = if self.producer_left {
                panel::Side::Left
            } else {
                panel::Side::Right
            };
            self.thread_sidebar(ctx, side);
            SidePanel::new(side, "producer")
                .default_width(width)
                .width_range(288.0..=(ctx.screen_rect().width() - 698.).clamp(288., 670.))
                .resizable(true)
                .frame(frame(PANEL, 15, 12))
                .show(ctx, |ui| {
                    // Only the divider owns this width. A wide message or menu must
                    // never feed its measurements back into the persisted panel size.
                    ui.set_width(ui.available_width());
                    let mut content =
                        ui.new_child(UiBuilder::new().id_salt(("session", self.workspace.id)));
                    self.producer_ui(&mut content);
                });
        }
        self.after_threads(ctx, thread_stamp);
        CentralPanel::default()
            .frame(frame(BASE, 0, 0))
            .show(ctx, |ui| {
                self.editor_panel(ui);
                CentralPanel::default()
                    .frame(frame(BASE, 10, 9))
                    .show_inside(ui, |ui| {
                        ui.push_id(("arrangement", self.workspace.id), |ui| {
                            self.arrangement(ui)
                        });
                    });
            });
        if let Some(target) = self.scrubbing {
            if ctx.input(|i| !i.focused || i.key_pressed(Key::Escape)) {
                self.scrubbing = None;
            } else if ctx.input(|i| i.pointer.primary_released()) {
                self.seek(target);
            } else if !ctx.input(|i| i.pointer.primary_down()) {
                self.scrubbing = None;
            }
        }
        if !self.recording.open {
            self.plugin_ui(ctx);
        }
        history::show(ctx, &mut self.history.versions);
        self.recording_ui(ctx);
        if dock != self.dock || focus.primary.track != self.track || focus.primary.clip != self.clip
        {
            self.history.versions.flush()
        }
        let changed = before != self.project;
        if changed {
            match self.project.validate() {
                Ok(()) => {
                    files::compact(&mut self.project);
                    self.history.versions.edit(&before, &self.project, None);
                    self.history
                        .record(before, focus, ctx.input(|i| i.pointer.primary_down()));
                    self.changed()
                }
                Err(e) => {
                    self.project = before;
                    self.repair_selection();
                    self.error = Some(e.to_string())
                }
            }
        }
        self.ghost_update(ctx, changed);
        self.history.versions.proposal = None;
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.drag = None;
            self.history.finish()
        }
        if self.pending.is_none() && self.error.is_none() && !self.recording.open {
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                if path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("vibe"))
                {
                    self.dropped = Some(path);
                    self.queue(Action::Open);
                } else if let Err(e) = self.import(&path) {
                    self.error = Some(e.to_string())
                }
            }
            if let Some(a) = self.action.take() {
                if self.file_job.is_some() && !matches!(a, Action::Undo | Action::Redo) {
                    self.dropped = None;
                    self.error = Some("Wait for the current file operation to finish.".into())
                } else if self.projects.saving()
                    && !matches!(a, Action::Undo | Action::Redo | Action::SaveAs)
                {
                    if !self.projects.defer_during_autosave(a) {
                        self.dropped = None;
                        self.projects.show_pending_save();
                    }
                } else if matches!(a, Action::Close) && self.exporting.is_some() {
                    self.error = Some("Wait for the WAV export to finish before closing.".into())
                } else if self.sync_before_switch(a) || self.wait_for_save(ctx, a) {
                    // The worker will requeue this action after saving.
                } else if matches!(a, Action::Save)
                    && self.autosaving()
                    && !self.projects.linked()
                    && !self.projects.awaiting_link()
                {
                    self.status = "Saved on this device".into();
                } else if matches!(a, Action::Close | Action::CloseProject)
                    && self.closing_work(matches!(a, Action::Close))
                    && (!self.autosaving()
                        || (0..self.project_count()).any(|i| {
                            (matches!(a, Action::Close) || self.project_index() == i)
                                && self.project_at(i).1.has_work()
                        })
                        || (matches!(a, Action::CloseProject) && self.dirty))
                {
                    if matches!(a, Action::Close) && !self.autosaving() {
                        self.prepare_close();
                    }
                    self.pending = Some(a);
                } else if let Err(e) = self.perform(a) {
                    self.error = Some(e.to_string())
                }
            }
        }
        if self.credits {
            studio_window(ctx, "Credits", &mut self.credits, 285., |ui| {
                ui.label(title(concat!("Vibe  ·  ", env!("CARGO_PKG_VERSION")), 18.));
                ui.label("Created by Criston Jackson");
                ui.separator();
                #[cfg(not(windows))]
                ui.hyperlink_to(
                    "Inter · SIL Open Font License",
                    "https://github.com/rsms/inter/blob/v4.1/LICENSE.txt",
                );
                ui.hyperlink_to("Shared Icons", "https://github.com/cristonj/shared-icons");
                ui.hyperlink_to(
                    "Source and licenses",
                    "https://github.com/cristonj/Vibe-DAW",
                );
            });
        }
        self.project_window(ctx);
        self.sound_controls(ctx);
        self.settings_window(ctx);
        self.store_prefs();
        self.dialogs(ctx);
        self.play_control_sound(ctx);
        self.capture(ctx);
        if self.workspace.switched {
            self.workspace.switched = false;
            Popup::close_all(ctx);
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id)
                }
            });
            ctx.request_repaint();
        }
        if let Err(e) = self.autosave(ctx) {
            self.closing = false;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.error = Some(format!(
                "Automatic save failed. Your projects remain open. {e:#}"
            ));
        }
        if self.closing {
            self.flush_threads();
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
    }
}
