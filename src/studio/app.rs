//! Window state, startup preferences and initial project selection.

use super::*;

#[derive(Clone, Copy, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Dock {
    Editor,
    Mixer,
    Automation,
    Cues,
    Rack,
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
    Demo,
    OpenCloud,
    Open,
    Save,
    SaveAs,
    Import,
    ExportProject,
    Wav,
    Midi,
    MidiTrack,
    MidiClip,
    Undo,
    Revert(u64),
    Redo,
    Close,
}

/// State shared by all editors and project tabs in one native window.
pub struct Studio {
    pub(crate) prompt: prompter::Prompt,
    pub(crate) ghost: ghost::Ghost,
    pub(super) workspace: workspace::Workspace,
    pub project: Project,
    pub(super) baseline: Option<Project>,
    pub(super) path: Option<PathBuf>,
    pub(super) dirty: bool,
    pub(crate) history: History,
    pub(super) typing: Option<super::typing::Typing>,
    pub(super) action: Option<Action>,
    pub(super) pending: Option<Action>,
    pub(super) closing: bool,
    pub(super) player: Option<audio::Player>,
    pub(crate) playing: bool,
    pub beat: f32,
    /// Where playback started. Stop goes back there.
    pub(super) play_origin: f32,
    pub scrubbing: Option<f32>,
    pub status: String,
    pub(crate) last_status: String,
    pub(super) status_until: Option<std::time::Instant>,
    pub error: Option<String>,
    pub(super) picker: super::picker::Picker,
    /// Files dropped on the window, waiting for the end of the frame.
    pub(crate) drops: Vec<PathBuf>,
    /// Files opened from outside Vibe, which wait until it can open them.
    pub(super) arriving: Vec<PathBuf>,
    pub(super) drop_time: f64,
    /// Where files over the arrangement would land.
    pub(crate) drop_place: Option<super::library::Place>,
    pub(super) question: Option<super::import::Question>,
    pub(super) file_job: Option<storage::FileJob>,
    pub(super) projects: projects::Projects,
    pub(crate) library: super::library::Library,
    pub(super) mix: super::mix::MixDialog,
    pub(super) stem_options: audio::Stems,
    pub(crate) edits: std::cell::RefCell<crate::editor::audio::work::Slot>,
    /// An audio tool being set up.
    pub(crate) trial: Option<crate::editor::audio::trial::Trial>,
    pub(super) exports: super::exports::Exports,
    /// Work that failed, shown until it is dismissed or something succeeds.
    pub(crate) failure: Option<String>,
    pub track: usize,
    pub clip: Option<usize>,
    pub(crate) picked: Picked,
    pub notes_selected: std::collections::BTreeSet<usize>,
    pub selected_range: Option<(f32, f32)>,
    pub clips_selected: std::collections::BTreeSet<(usize, usize)>,
    /// Tracks picked together, by identity. Empty unless there are several.
    pub(crate) tracks_selected: std::collections::BTreeSet<u64>,
    /// Notes and lyrics picked together. Holds `selected_cue` when not empty.
    pub(crate) cues_selected: std::collections::BTreeSet<usize>,
    pub note: Option<usize>,
    pub dock: Dock,
    pub(crate) floating: Floating,
    pub(crate) panes: panes::Panes,
    /// Timelines scroll along while the song plays.
    pub(crate) follow: bool,
    pub(crate) follow_mode: crate::editor::FollowMode,
    /// The master volume has room in the top bar.
    pub(super) volume_above: bool,
    pub(crate) metronome: metronome::Metronome,
    pub(crate) speakers: loudness::Speakers,
    /// A click that began with Control held, which is a right-click on a Mac.
    pub(super) control_click: bool,
    pub(super) autoscroll: super::autoscroll::Autoscroll,
    pub lane: crate::automation::LaneEditor,
    /// The master in the shape of a track while its lane is edited.
    pub(crate) master_lanes: Track,
    pub(crate) rack: crate::editor::rack::Rack,
    pub(super) recording: recording::Recorder,
    pub(super) plugged: plugged::Plugged,
    pub(crate) controls: controllers::Controllers,
    pub(crate) inserts: inserts::Inserts,
    pub(crate) snap: crate::editor::Snap,
    pub zoom: f32,
    /// A zoom step from the keyboard, for the next arrangement frame. Zero fits.
    pub(crate) zoom_by: Option<f32>,
    /// Beats to fill the arrangement with, next frame.
    pub(crate) zoom_range: Option<(f32, f32)>,
    pub pitch_top: i32,
    pub velocity: f32,
    pub length: f32,
    /// A held clip: its start, its length and the edge.
    pub drag: Option<(f32, f32, u8)>,
    pub(crate) note_drag: Option<(f32, f32, crate::editor::NoteGrip)>,
    /// The tool in the piano roll, what it writes, and whether that and moved
    /// notes stay in the song's key.
    pub(crate) pen: crate::editor::draw::Pen,
    pub(crate) stamp: crate::editor::draw::Stamp,
    pub(crate) in_key: bool,
    /// A right click removes a note instead of opening its menu.
    pub(crate) right_erases: bool,
    pub(crate) sketch: Option<crate::editor::draw::Sketch>,
    pub(crate) eraser: Option<crate::editor::draw::Eraser>,
    /// Whether the drum hits under the pointer are being added, and its last spot.
    pub(crate) drum_stroke: Option<(bool, eframe::egui::Pos2)>,
    pub selected_cue: usize,
    pub producer: Producer,
    pub show_producer: bool,
    pub producer_left: bool,
    pub count_time: bool,
    pub(super) keys: super::shortcuts::KeyEditor,
    pub(super) settings_open: bool,
    pub(crate) book: super::settings::Book,
    pub(super) credits: bool,
    pub(super) palette: super::palette::Palette,
    pub(crate) updates: crate::updates::Updates,
    pub(super) sounds: feedback::Sounds,
    pub focus_prompt: bool,
    pub(crate) meters: crate::mixer::Meters,
    pub(crate) section: Option<super::playback::Section>,
    pub(crate) glow: super::glow::Glow,
    pub(crate) guide: super::guide::Guide,
    pub roll_focus: bool,
    pub drum_lanes: Vec<(u8, String)>,
    /// The song as it plays, for the spectrum and loudness displays.
    pub(crate) heard: audio::Listener,
    pub(super) playhead: update::Playhead,
    pub(super) dropped: Option<PathBuf>,
    pub(super) capture: Option<PathBuf>,
    pub(super) frames: u32,
    pub(super) window: window_memory::WindowMemory,
    pub(super) wordmark: Wordmark,
    pub(super) integrated_header: bool,
    #[cfg(windows)]
    pub(super) pin: taskbar::Pin,
}
impl Studio {
    pub(crate) fn active_tab_id(&self) -> u64 {
        self.workspace.id
    }
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme(&cc.egui_ctx);
        // These keys zoom the timeline. Settings has the interface size.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let capture = std::env::var_os("VIBE_SCREENSHOT").map(PathBuf::from);
        let demo = capture
            .as_ref()
            .and_then(|_| showcase::song())
            .unwrap_or_else(Project::demo);
        let mut s = Self {
            workspace: workspace::Workspace::new(capture.is_some()),
            project: demo.clone(),
            baseline: Some(demo),
            path: None,
            dirty: false,
            history: History::default(),
            ghost: Default::default(),
            typing: None,
            action: None,
            pending: None,
            closing: false,
            player: None,
            playing: false,
            beat: 0.,
            play_origin: 0.,
            scrubbing: None,
            status: String::new(),
            last_status: String::new(),
            status_until: None,
            error: None,
            picker: Default::default(),
            drops: vec![],
            arriving: vec![],
            drop_time: 0.,
            drop_place: None,
            question: None,
            file_job: None,
            projects: projects::Projects::new(capture.is_some()),
            library: Default::default(),
            mix: Default::default(),
            stem_options: Default::default(),
            edits: Default::default(),
            exports: Default::default(),
            failure: None,
            track: 0,
            clip: Some(0),
            picked: Picked::Nothing,
            notes_selected: Default::default(),
            clips_selected: Default::default(),
            tracks_selected: Default::default(),
            cues_selected: Default::default(),
            selected_range: None,
            note: None,
            dock: Dock::Mixer,
            floating: Floating::default(),
            panes: panes::Panes::default(),
            follow: true,
            follow_mode: crate::editor::FollowMode::Center,
            volume_above: true,
            metronome: Default::default(),
            speakers: Default::default(),
            control_click: false,
            autoscroll: Default::default(),
            lane: Default::default(),
            master_lanes: Project::default().master_track(),
            rack: Default::default(),
            recording: Default::default(),
            plugged: Default::default(),
            controls: Default::default(),
            inserts: Default::default(),
            snap: crate::editor::Snap::SIXTEENTH,
            zoom: 1.,
            zoom_by: None,
            zoom_range: None,
            pitch_top: 65,
            velocity: 0.76,
            length: 0.5,
            drag: None,
            note_drag: None,
            pen: Default::default(),
            stamp: Default::default(),
            in_key: false,
            right_erases: false,
            sketch: None,
            eraser: None,
            drum_stroke: None,
            selected_cue: 0,
            producer: if capture.is_none() && !cfg!(test) {
                Producer::restore()
            } else {
                Producer::default()
            },
            show_producer: true,
            producer_left: false,
            count_time: false,
            keys: Default::default(),
            settings_open: false,
            book: Default::default(),
            credits: false,
            palette: Default::default(),
            updates: Default::default(),
            sounds: feedback::Sounds::default(),
            focus_prompt: false,
            meters: Default::default(),
            prompt: Default::default(),
            section: None,
            trial: None,
            glow: Default::default(),
            guide: Default::default(),
            roll_focus: true,
            drum_lanes: vec![],
            heard: Default::default(),
            playhead: Default::default(),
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
            window: window_memory::WindowMemory::new(cc.storage),
        };
        if s.capture.is_some() {
            // Save menus in their settled state even on high-refresh displays.
            cc.egui_ctx.style_mut(|style| style.animation_time = 0.);
            match std::env::var("VIBE_VIEW").as_deref() {
                Ok("audio") => {
                    let sample = crate::files::Sample::decode(
                        include_bytes!("../producer/sample_catalog/guitar-e3.wav").to_vec(),
                        usize::MAX,
                    )
                    .unwrap();
                    let mut t = Track::new("Guitar", Sound::Audio);
                    t.tint = Some([68, 197, 178]);
                    let mut c = Clip::new(
                        "Acoustic guitar",
                        0.,
                        sample.seconds() * s.project.bpm / 60.,
                    );
                    c.sample = Some(s.project.samples.len());
                    c.fade_out = 0.16;
                    s.project.samples.push(sample);
                    t.clips.push(c);
                    s.project.tracks.insert(0, t);
                    s.select(0, Some(0));
                    s.dock = Dock::Editor;
                    s.baseline = Some(s.project.clone());
                }
                Ok("song") => s.showcase(),
                Ok("team") => s.showcase_team(),
                Ok("producer") => s.producer.example(),
                Ok("auto") => s.producer.example_auto(),
                Ok("samples") => s.library.example(),
                Ok("favorites") => {
                    s.library.example();
                    s.library.example_favorites();
                }
                Ok("reply") => s.producer.example_reply(&s.project),
                Ok("patterns") => s.library.show_patterns(),
                Ok("plug-in") => {
                    let entry = crate::plugins::approved().into_iter().next();
                    if let Some(e) = entry
                        && s.insert_plugin(&e.uid).is_ok()
                    {
                        s.library.show_presets(&e.uid);
                    }
                }
                Ok("mix") => s.mix.open = true,
                Ok("lanes") => {
                    s.automation_example();
                    let t = &mut s.project.tracks[0].automation;
                    for (target, points) in [
                        (
                            AutomationTarget::Volume,
                            [(0., -20.), (16., -3.), (30., -9.)],
                        ),
                        (AutomationTarget::Pan, [(0., -0.6), (8., 0.4), (24., 0.)]),
                    ] {
                        let points = points.map(|(b, v)| AutomationPoint::new(b, v));
                        t.lane_mut(target).points = points.to_vec().into();
                    }
                }
                Ok("fade") => {
                    crate::edit::fade_out(&mut s.project, 4).expect("the demo has clips");
                    s.open_automation(MASTER, AutomationTarget::Volume);
                }
                Ok("vst") => {
                    let slot = |name: &str| -> crate::plugins::Slot {
                        serde_json::from_value(serde_json::json!({
                            "uid": "a".repeat(32), "name": name, "instrument": false,
                            "bypass": false, "settings": []
                        }))
                        .expect("a plain slot")
                    };
                    let names = [
                        "Air EQ", "Tape", "Room", "Glue", "Width", "De-ess", "Slap", "Tilt",
                        "Limiter",
                    ];
                    s.project.tracks[0].inserts = names.map(slot).to_vec().into();
                    let track = s.project.tracks[0].clone();
                    s.inserts.open(&track);
                }
                Ok("effects") => {
                    for target in [AutomationTarget::Volume, AutomationTarget::Pan] {
                        let points = vec![AutomationPoint::new(0., 0.)];
                        s.project.tracks[2].automation.lane_mut(target).points = points.into();
                    }
                    let t = &mut s.project.tracks[0];
                    let points = vec![AutomationPoint::new(0., 0.5)];
                    t.automation.lane_mut(AutomationTarget::Space).points = points.into();
                    let fx = &mut s.project.tracks[0].fx;
                    *fx = crate::mixer::preset("Vocal");
                    fx.eq[1].kind = BandKind::Notch;
                    fx.gate = Some(Default::default());
                    fx.limiter_db = Some(-1.);
                    let channel = s.project.tracks[0].channel_id();
                    s.inserts.panel.effects = Some(Some(channel));
                    s.floating.effects.size = Some([620., 760.]);
                    s.floating.effects.position = Some([300., 60.]);
                }
                Ok("key") => cc
                    .egui_ctx
                    .data_mut(|d| d.insert_temp(Id::new("song key"), true)),
                Ok("landing") => {
                    s.producer.example_busy();
                    let mut song = s.project.clone();
                    song.tracks[1].volume_db -= 4.;
                    for n in song.tracks[0].clips[0].notes.iter_mut().skip(2).step_by(3) {
                        n.pitch += 12;
                    }
                    song.tracks[3].clips.remove(0);
                    s.glow.follow(&s.project, &song);
                    s.project = song;
                    s.baseline = Some(s.project.clone());
                }
                Ok("busy") => s.producer.example_busy(),
                Ok("palette") => s.palette.open = true,
                Ok("playing") => s.playing = true,
                Ok("threads" | "tabs" | "sidebar") => {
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
                        s.workspace.sidebar.focus = false;
                    } else if std::env::var("VIBE_VIEW").as_deref() == Ok("sidebar") {
                        s.toggle_sidebar();
                    }
                }
                Ok("projects") => {
                    s.projects.open = true;
                    for name in [
                        "Slow bloom",
                        "Window Seat",
                        "Untitled - 4ca656d9",
                        "Last Light",
                        "Untitled - 82307770",
                    ] {
                        let path = std::env::temp_dir()
                            .join("Vibe Projects")
                            .join(format!("{name}.vibe"));
                        s.projects.recent.remember(&path);
                    }
                }
                Ok("connect") => s.projects.open_cloud().expect("offline capture"),
                Ok("cloud") => s.projects.example(),
                Ok("hosting") => s.projects.example_host(),
                Ok("sounds") => s.sounds.open = true,
                Ok("settings") => {
                    s.settings_open = true;
                    s.updates.example();
                    s.producer.example_accounts();
                    s.plugged.example();
                    s.book.example();
                    let page = std::env::var("VIBE_PAGE").unwrap_or_default();
                    s.book.page = super::settings::Page::named(&page).unwrap_or_default();
                }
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
                Ok("recording") => s.recording.example_take(),
                Ok("midi-input") => {
                    s.select(0, Some(0));
                    s.open_midi();
                }

                Ok("plugins") => s.inserts.open(&s.project.tracks[0]),
                Ok("automation") => {
                    s.automation_example();
                    s.baseline = Some(s.project.clone());
                }
                Ok(
                    mode @ ("autocomplete" | "accepted" | "suggest-drums" | "suggest-section"
                    | "suggest-lyric"),
                ) => {
                    // Leave the roll its full height instead of opening a lane.
                    cc.egui_ctx
                        .data_mut(|d| d.insert_temp(Id::new("demo chord"), true));
                    s.showcase_suggestion(mode)
                }
                Ok("roll" | "expression") => {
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
                    if std::env::var("VIBE_VIEW").as_deref() == Ok("expression") {
                        cc.egui_ctx
                            .data_mut(|d| d.insert_temp(Id::new("demo modulation"), true));
                        s.note = Some(3);
                        s.notes_selected.insert(3);
                        let c = &mut s.project.tracks[0].clips[0];
                        c.notes[3].expression.bend_to = -2.;
                        c.notes[3].expression.articulation = Articulation::Accent;
                        c.controls = vec![
                            ControlPoint {
                                control: crate::model::Control::Modulation,
                                beat: 0.,
                                value: 0.2,
                                glide: true,
                            },
                            ControlPoint {
                                control: crate::model::Control::Modulation,
                                beat: 2.,
                                value: 0.85,
                                glide: false,
                            },
                        ]
                        .into();
                    }
                    s.dock = Dock::Editor
                }
                Ok("drums") => {
                    s.select(2, Some(2));
                    s.dock = Dock::Editor
                }
                Ok("words" | "prompter" | "rest") => s.lyric_example(),
                Ok("cues") => s.dock = Dock::Cues,
                Ok("rack") => s.dock = Dock::Rack,
                Ok("pattern" | "rackmenu") => {
                    s.arrange_edit(|p| {
                        let id = crate::edit::rack_pattern_from(p, 0., 8.)?;
                        crate::edit::rename_rack_pattern(p, id, "Verse beat")?;
                        Ok(String::new())
                    });
                    if let Some(r) = crate::edit::rack_patterns(&s.project).first() {
                        s.open_rack_pattern(r.id);
                    }
                    if std::env::var("VIBE_VIEW").as_deref() == Ok("pattern") {
                        s.library.show_patterns();
                    }
                }
                Ok("lyrics") => {
                    s.dock = Dock::Cues;
                    s.selected_cue = 1;
                    s.project.cues[1].lyric = true;
                    s.project.cues[1].text = "One more side\nLet the needle find the groove\nYour shoes are by the door\nBut they’re still keeping time".into();
                    s.baseline = Some(s.project.clone());
                }
                _ => {}
            }
        }
        s.apply_prefs();
        if s.producer.studio_prefs().calm {
            s.wordmark = Wordmark::new(&cc.egui_ctx, true);
        }
        s.guide.welcome = s.capture.is_none() && !cfg!(test) && !s.producer.studio_prefs().toured;
        if s.capture.is_none() && !cfg!(test) {
            s.plugged.start(&cc.egui_ctx);
        }
        if s.capture.is_some() && showcase::folded() {
            s.panes.collapsed = true;
        }
        if s.capture.is_some()
            && let Ok(zoom) = std::env::var("VIBE_ZOOM")
            && let Ok(value) = zoom.parse::<f32>()
            && value.is_finite()
        {
            s.zoom = value.clamp(ZOOM_MIN, ZOOM_MAX);
        }
        if s.capture.is_some()
            && matches!(std::env::var("VIBE_VIEW").as_deref(), Ok("words" | "audio"))
        {
            s.show_producer = false;
        }
        s.floating = Floating::new(&s.producer);
        if s.capture.is_none() && !cfg!(test) {
            s.apply_devices();
        }
        #[cfg(target_os = "macos")]
        if s.capture.is_none() && !cfg!(test) {
            mac_app::attach(&cc.egui_ctx);
            s.arriving = mac_app::files();
        }
        let reopen = (s.capture.is_none() && s.producer.studio_prefs().reopen_last)
            .then(|| s.projects.recent.paths().first().cloned())
            .flatten()
            .filter(|p| p.is_file());
        // A double-click in Finder comes this way instead of as an argument.
        let first = (!s.arriving.is_empty()).then(|| s.arriving.remove(0));
        s.start_workspace(
            std::env::args_os()
                .nth(1)
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or(first)
                .or(reopen),
        );
        // Tall enough to show the whole suggested phrase.
        let phrase = std::env::var_os("VIBE_COMPACT").is_none()
            && matches!(
                std::env::var("VIBE_VIEW").as_deref(),
                Ok("autocomplete" | "accepted")
            );
        if s.capture.is_some()
            && let Some(height) = showcase::tray().or(phrase.then_some(432.))
        {
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(1080., height));
            let key = Id::new(("dock", s.workspace.id, false));
            cc.egui_ctx.data_mut(|d| {
                d.insert_persisted(key, egui::containers::panel::PanelState { rect })
            });
        }
        if s.capture.is_none() && !cfg!(test) {
            crate::updates::clean_up();
            crate::stems::fetch_ahead();
            if s.producer.studio_prefs().check_updates {
                s.updates.check(&cc.egui_ctx);
            }
        }
        s
    }
}
