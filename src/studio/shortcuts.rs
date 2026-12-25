//! Route keyboard commands according to focus and the active editor.

use super::*;
use crate::editor::draw::Pen;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub(crate) struct Chord {
    key: Key,
    command: bool,
    shift: bool,
    alt: bool,
}
impl Chord {
    fn read(events: &[Event]) -> Option<Self> {
        events.iter().find_map(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some(Self::of(*key, *modifiers)),
            _ => None,
        })
    }
    fn of(key: Key, m: Modifiers) -> Self {
        let command = m.command || m.ctrl;
        // Plus is Shift and Equals on many keyboards, and has its own number key.
        let plus = command && key == Key::Plus;
        Self {
            key: match key {
                Key::Plus if plus => Key::Equals,
                // What Shift makes of the brackets.
                Key::OpenCurlyBracket => Key::OpenBracket,
                Key::CloseCurlyBracket => Key::CloseBracket,
                key => key,
            },
            command,
            shift: m.shift && !plus,
            alt: m.alt,
        }
    }
    fn display(self) -> String {
        format!(
            "{}{}{}{}",
            if self.command {
                if cfg!(target_os = "macos") {
                    "Cmd+"
                } else {
                    "Ctrl+"
                }
            } else {
                ""
            },
            match self.alt {
                true if cfg!(target_os = "macos") => "Option+",
                true => "Alt+",
                false => "",
            },
            if self.shift { "Shift+" } else { "" },
            match self.key {
                Key::Comma => ",",
                Key::Equals => "=",
                Key::Minus => "-",
                Key::OpenBracket => "[",
                Key::CloseBracket => "]",
                key => key.name(),
            }
        )
    }
}
/// Where a shortcut works.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// Also while typing, when the keys include Ctrl or Command.
    Global,
    /// Also while Settings, Export or the wide browser is open.
    Transport,
    Studio,
}
struct Row {
    command: Command,
    /// Bindings are saved under this name. Never change it.
    id: &'static str,
    label: &'static str,
    keys: Chord,
    scope: Scope,
    /// Everyday words for the same thing.
    words: &'static str,
}
macro_rules! commands {
    ($($command:ident, $id:literal, $label:literal, [$($part:ident)+], $scope:ident, $words:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub(crate) enum Command { $($command,)* }
        const ALL: &[Row] = &[$(Row {
            command: Command::$command,
            id: $id,
            label: $label,
            keys: chord!($($part)+),
            scope: Scope::$scope,
            words: $words,
        },)*];
    }
}
macro_rules! chord {
    (@ $c:expr, Ctrl $($rest:ident)+) => { chord!(@ Chord { command: true, ..$c }, $($rest)+) };
    (@ $c:expr, Alt $($rest:ident)+) => { chord!(@ Chord { alt: true, ..$c }, $($rest)+) };
    (@ $c:expr, Shift $($rest:ident)+) => { chord!(@ Chord { shift: true, ..$c }, $($rest)+) };
    (@ $c:expr, $key:ident) => { Chord { key: Key::$key, ..$c } };
    ($($part:ident)+) => {
        chord!(@ Chord { key: Key::Space, command: false, shift: false, alt: false }, $($part)+)
    };
}
commands! {
    Play, "Play or pause", "Play or pause", [Space], Transport, "start listen hear pause";
    Stop, "Stop and rewind", "Stop", [Home], Transport, "halt beginning rewind";
    Record, "Record", "Record", [R], Studio, "microphone take audio midi";
    LoopToggle, "Loop on or off", "Loop on or off", [C], Transport, "repeat cycle";
    Metronome, "Metronome on or off", "Metronome on or off", [K], Transport, "click beat tempo count";
    BarBack, "Back one bar", "Back one bar", [PageUp], Transport, "previous rewind playhead";
    BarOn, "Forward one bar", "Forward one bar", [PageDown], Transport, "next playhead";
    CueBack, "Previous section", "Previous section", [Shift PageUp], Transport, "cue marker back playhead";
    CueOn, "Next section", "Next section", [Shift PageDown], Transport, "cue marker forward playhead";
    Follow, "Follow playhead", "Follow playhead", [Ctrl L], Studio, "scroll along view auto";
    Listen, "Listen to selection", "Listen to selection", [Shift Space], Studio, "";
    Loop, "Loop selection", "Loop selection", [Ctrl Shift Space], Studio, "";
    Suggest, "Suggest what comes next", "Suggest what comes next", [Ctrl Space], Studio, "ghost autocomplete idea continue";
    IdeaListen, "Listen to a suggestion", "Listen to a suggestion", [Alt P], Studio, "ghost idea preview";
    IdeaBack, "Previous suggestion", "Previous suggestion", [Alt OpenBracket], Studio, "ghost idea alternative";
    IdeaOn, "Next suggestion", "Next suggestion", [Alt CloseBracket], Studio, "ghost idea alternative";
    Undo, "Undo", "Undo", [Ctrl Z], Studio, "";
    Redo, "Redo", "Redo", [Ctrl Shift Z], Studio, "";
    AltRedo, "Redo (alternate)", "Redo (alternate)", [Ctrl Y], Studio, "";
    Duplicate, "Duplicate", "Duplicate", [Ctrl D], Studio, "copy repeat";
    Delete, "Delete selection", "Delete selection", [Delete], Studio, "remove";
    Split, "Split at playhead", "Split at playhead", [S], Studio, "cut slice";
    Find, "Find and replace", "Find and replace", [Ctrl F], Studio, "search rename";
    Mute, "Mute track", "Mute track", [M], Studio, "silence";
    Solo, "Solo track", "Solo track", [Shift S], Studio, "alone";
    AddTrack, "Add track", "Add track", [Ctrl Shift T], Studio, "new instrument";
    ZoomIn, "Zoom in", "Zoom in", [Ctrl Equals], Studio, "timeline larger closer";
    ZoomOut, "Zoom out", "Zoom out", [Ctrl Minus], Studio, "timeline smaller wider";
    ZoomFit, "Zoom to fit", "Zoom to fit", [Ctrl Num0], Studio, "timeline whole song 100%";
    ZoomSelection, "Zoom to selection", "Zoom to selection", [Z], Studio, "timeline clips bars closer";
    DrawNotes, "Draw by dragging", "Draw by dragging", [B], Studio, "pencil pen write notes automation piano roll curve";
    PaintNotes, "Paint notes", "Paint notes", [P], Studio, "brush draw repeat run piano roll";
    EraseNotes, "Erase notes", "Erase notes", [E], Studio, "eraser rubber remove delete piano roll";
    ShowEditor, "Show notes", "Show piano roll", [Alt Num1], Studio, "editor midi drums audio clip";
    ShowRack, "Show rack", "Show rack", [Alt Num2], Studio, "instruments steps patterns";
    ShowMixer, "Show mixer", "Show mixer", [Alt Num3], Studio, "volume pan levels loudness";
    ShowAutomation, "Show automation", "Show automation", [Alt Num4], Studio, "change over time envelope curve";
    ShowCues, "Show lyrics", "Show lyrics and notes", [Alt Num5], Studio, "words text sections cues";
    Teleprompter, "Teleprompter", "Teleprompter", [L], Studio, "lyrics words sing stage";
    Rename, "Rename project", "Rename project", [F2], Studio, "title name song";
    Producer, "Focus Producer", "Focus Producer", [Ctrl K], Global, "ai chat ask prompt agent";
    Threads, "Find threads", "Find threads", [Ctrl P], Global, "chats conversations";
    NewThread, "New thread", "New thread", [Ctrl T], Global, "chat conversation ask";
    Sidebar, "Toggle sidebar", "Toggle sidebar", [Ctrl B], Global, "thread list column";
    History, "Version history", "Version history", [Ctrl H], Global, "versions revert restore go back";
    Projects, "Browse projects", "Browse projects", [Ctrl Shift O], Global, "recent songs sync cloud";
    Open, "Open file", "Open file", [Ctrl O], Global, "load project";
    New, "New project", "New project", [Ctrl N], Global, "song create";
    Fork, "Fork project", "Fork project", [Ctrl Shift N], Global, "copy duplicate branch take";
    Close, "Close project", "Close project", [Ctrl W], Global, "tab";
    Next, "Next project", "Next project", [Ctrl Tab], Global, "tab switch";
    Previous, "Previous project", "Previous project", [Ctrl Shift Tab], Global, "tab switch";
    Save, "Save", "Save", [Ctrl S], Global, "";
    SaveAs, "Save as", "Save as", [Ctrl Shift S], Global, "copy";
    Import, "Import audio", "Import audio or MIDI", [Ctrl I], Global, "add file recording sample";
    Export, "Export audio", "Export audio", [Ctrl E], Global, "render bounce wav mp3 share download";
    Settings, "Settings", "Settings", [Ctrl Comma], Global, "preferences options";
    Palette, "Find any action", "Find any action", [Ctrl Shift P], Global, "";
}
impl Row {
    /// The keys a command starts with on this system.
    fn preset(&self) -> Chord {
        if cfg!(target_os = "macos") {
            mac(self.command).unwrap_or(self.keys)
        } else {
            self.keys
        }
    }
}
/// Command with Space, H and Tab belong to macOS, which never passes them on.
fn mac(command: Command) -> Option<Chord> {
    Some(match command {
        Command::Suggest => chord!(Alt Space),
        Command::History => chord!(Ctrl Shift H),
        Command::Next => chord!(Ctrl Shift CloseBracket),
        Command::Previous => chord!(Ctrl Shift OpenBracket),
        _ => return None,
    })
}
/// Keys that always do the same thing, for the list in Settings.
const FIXED: &[(&str, &str)] = &[
    ("Copy", "Ctrl+C"),
    ("Cut", "Ctrl+X"),
    ("Paste", "Ctrl+V"),
    ("Select all", "Ctrl+A"),
    ("Clear the selection", "Esc"),
    ("Move notes, clips or automation points", "Arrows"),
    ("Move notes an octave", "Shift+Up/Down"),
    ("Change the length of notes or clips", "Shift+Left/Right"),
    ("Go to the next note, clip or point", "Alt+Arrows"),
    ("Accept a suggestion", "Tab"),
    ("Accept part of a suggestion", "Ctrl+Right"),
    ("Send to Producer", "Enter"),
];

/// The groups in Settings, in order.
const PARTS: [&str; 6] = [
    "Playback and recording",
    "Editing",
    "Suggestions",
    "View",
    "Producer",
    "Projects and files",
];
impl Command {
    /// Where Settings lists it, as a place in `PARTS`.
    fn part(self) -> usize {
        use Command::*;
        match self {
            Play | Stop | Record | LoopToggle | Metronome | BarBack | BarOn | CueBack | CueOn
            | Listen | Loop => 0,
            Undo | Redo | AltRedo | Duplicate | Delete | Split | Find | Mute | Solo | AddTrack
            | DrawNotes | PaintNotes | EraseNotes => 1,
            Suggest | IdeaListen | IdeaBack | IdeaOn => 2,
            Follow | ZoomIn | ZoomOut | ZoomFit | ZoomSelection | ShowEditor | ShowRack
            | ShowMixer | ShowAutomation | ShowCues | Teleprompter | Settings | Palette => 3,
            Producer | Threads | NewThread | Sidebar => 4,
            Rename | History | Projects | Open | New | Fork | Close | Next | Previous | Save
            | SaveAs | Import | Export => 5,
        }
    }
    pub(super) fn all() -> impl Iterator<Item = Self> {
        ALL.iter().map(|row| row.command)
    }
    fn row(self) -> &'static Row {
        &ALL[self as usize]
    }
    pub(super) fn name(self) -> &'static str {
        self.row().label
    }
    pub(super) fn words(self) -> &'static str {
        self.row().words
    }
    /// What to press in a test, which is not the same on every system.
    #[cfg(test)]
    pub(super) fn default_keys(self) -> (Key, Modifiers) {
        let keys = self.row().preset();
        let held = Modifiers {
            alt: keys.alt,
            shift: keys.shift,
            command: keys.command,
            ctrl: keys.command && !cfg!(target_os = "macos"),
            mac_cmd: keys.command && cfg!(target_os = "macos"),
        };
        (keys.key, held)
    }
    fn custom(self, producer: &crate::panel::Producer) -> Option<Chord> {
        let keys = self.row().preset();
        let set = producer.key_binding(self.row().id, keys);
        (set != keys).then_some(set)
    }
    /// The keys in use. A key someone chose wins over another command's default.
    fn keys(self, producer: &crate::panel::Producer) -> Option<Chord> {
        self.custom(producer).or_else(|| {
            let keys = self.row().preset();
            let taken = Self::all().any(|c| c != self && c.custom(producer) == Some(keys));
            (!taken).then_some(keys)
        })
    }
    /// The keys as written on this system. Empty when it has none.
    pub(crate) fn hint(self, producer: &crate::panel::Producer) -> String {
        self.keys(producer).map(Chord::display).unwrap_or_default()
    }
    /// Text with the keys after it, such as "Undo · Ctrl+Z".
    pub(crate) fn tip(self, text: &str, producer: &crate::panel::Producer) -> String {
        match self.hint(producer) {
            keys if keys.is_empty() => text.into(),
            keys => format!("{text} · {keys}"),
        }
    }
}
/// What a confirmation in Settings is about to clear.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reset {
    Keys,
    Everything,
}
#[derive(Default)]
pub(super) struct KeyEditor {
    search: String,
    pub recording: Option<usize>,
    pub error: String,
    pub reset: Option<Reset>,
}
impl Studio {
    pub(crate) fn key_hint(&self, command: Command) -> String {
        command.hint(&self.producer)
    }
    /// "Duplicated clip · Ctrl+Z to undo".
    pub(crate) fn undo_note(&self, text: &str) -> String {
        match self.key_hint(Command::Undo) {
            keys if keys.is_empty() => text.into(),
            keys => format!("{text} · {keys} to undo"),
        }
    }
    #[cfg(test)]
    pub(super) fn rebind(&mut self, command: Command, key: Key, modifiers: Modifiers) {
        let row = command.row();
        self.producer
            .set_key(row.id, Chord::of(key, modifiers), row.preset());
    }
    fn binding(&self, chord: Chord) -> Option<Command> {
        Command::all().find(|c| c.keys(&self.producer) == Some(chord))
    }
    /// Option with a key also types a character on a Mac, which would put a
    /// suggestion away. Shortcuts drop it, and typing keeps it.
    pub(super) fn option_text(&self, ctx: &Context, raw: &mut RawInput) {
        use Command::{IdeaBack, IdeaListen, IdeaOn, Suggest};
        let typing = typing::field(ctx).is_some();
        let lyrics = song_text(ctx);
        let idea = self.ghost.active();
        let mut shortcut = false;
        raw.events.retain(|e| match e {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                shortcut = modifiers.alt
                    && match self.binding(Chord::of(*key, *modifiers)) {
                        Some(IdeaListen | IdeaBack | IdeaOn) => idea || !typing,
                        Some(Suggest) => lyrics || !typing,
                        command => command.is_some() && !typing,
                    };
                true
            }
            Event::Text(_) => !std::mem::take(&mut shortcut),
            _ => true,
        });
    }
    /// Takes the keys of one command from this frame's input, if pressed.
    pub(super) fn pressed(&self, ctx: &Context, command: Command) -> bool {
        let Some(keys) = command.keys(&self.producer) else {
            return false;
        };
        ctx.input_mut(|i| {
            let count = i.events.len();
            i.events.retain(|e| {
                !matches!(e, Event::Key { key, pressed: true, modifiers, .. }
                    if Chord::of(*key, *modifiers) == keys)
            });
            i.events.len() != count
        })
    }
    pub(super) fn edit_keys(&mut self, ui: &mut Ui) {
        let strip = vec2(ui.available_width(), 32.);
        ui.allocate_ui_with_layout(strip, Layout::right_to_left(Align::Center), |ui| {
            if ui.ink_button("Reset keys").clicked() {
                self.keys.reset = Some(Reset::Keys);
            }
            // The button takes what it needs and the field gets the rest.
            let room = ui.available_width() - 2. * ui.spacing().button_padding.x - 4.;
            ui.add(input_box(
                TextEdit::singleline(&mut self.keys.search)
                    .desired_width(room)
                    .hint_text(RichText::new("Find an action or shortcut").color(DIM)),
                true,
            ));
        });
        if let Some(i) = self.keys.recording
            && let Some(chord) = ui.input(|input| Chord::read(&input.events))
        {
            let (cmd, id, default) = (ALL[i].command, ALL[i].id, ALL[i].preset());
            if chord.key == Key::Escape {
                self.keys.recording = None;
                self.keys.error.clear();
            } else if let Some(other) = self.binding(chord).filter(|c| *c != cmd) {
                self.keys.error = format!("Already assigned to {}", other.name());
            } else if matches!(
                chord.key,
                Key::Enter | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
            ) || (!chord.command && chord.key == Key::Tab)
                || (chord.command && matches!(chord.key, Key::A | Key::C | Key::V | Key::X))
            {
                self.keys.error = "Reserved for editing or navigation".into();
            } else {
                self.producer.set_key(id, chord, default);
                self.keys.recording = None;
                self.keys.error.clear();
            }
        }
        if self.keys.error.is_empty() {
            label(ui, "Select a shortcut and press the new keys. Esc cancels.")
        } else {
            ui.colored_label(PINK, &self.keys.error);
        }
        let query = self.keys.search.trim().to_lowercase();
        let mut order: Vec<_> = ALL.iter().enumerate().collect();
        order.sort_by_key(|(_, row)| row.command.part());
        let mut part = None;
        for (i, row) in order {
            let (id, name, default) = (row.id, row.label, row.preset());
            let value = row.command.keys(&self.producer);
            let text = value.map_or_else(|| "None".into(), Chord::display);
            if super::palette::rank(name, &[&text, row.words], &query).is_none() {
                continue;
            }
            if part != Some(row.command.part()) {
                part = Some(row.command.part());
                settings::group(ui, PARTS[row.command.part()]);
            }
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let active = self.keys.recording == Some(i);
                        if ui
                            .add(
                                InkButton::selectable(
                                    active,
                                    if active { "Press keys…" } else { &text },
                                )
                                .fill(if active { ACCENT } else { RAISED })
                                .min_size(vec2(0., 26.)),
                            )
                            .on_hover_text(format!("Default  {}", default.display()))
                            .clicked()
                        {
                            self.keys.recording = Some(i);
                            self.keys.error.clear();
                        }
                        if row.command.custom(&self.producer).is_some()
                            && ui.small_button("Reset").clicked()
                        {
                            if let Some(other) = self.binding(default) {
                                self.keys.error = format!("Already assigned to {}", other.name())
                            } else {
                                self.producer.set_key(id, default, default);
                                self.keys.error.clear()
                            }
                        }
                    });
                })
            });
        }
        let mut headed = false;
        for (name, keys) in FIXED {
            let keys = if cfg!(target_os = "macos") {
                keys.replace("Ctrl+", "Cmd+")
            } else {
                (*keys).into()
            };
            if super::palette::rank(name, &[&keys], &query).is_none() {
                continue;
            }
            if !std::mem::replace(&mut headed, true) {
                settings::group(ui, "Always the same");
            }
            ui.horizontal(|ui| {
                ui.label(*name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| label(ui, &keys));
            });
        }
    }
    /// Asks before clearing settings, and says which ones.
    pub(super) fn confirm_reset(&mut self, ctx: &Context) {
        let Some(reset) = self.keys.reset else { return };
        let (heading, cleared) = match reset {
            Reset::Keys => ("Reset keys?", "Every shortcut goes back to its default."),
            Reset::Everything => (
                "Restore defaults?",
                "This clears your shortcuts, sound devices, panel layout and all preferences.",
            ),
        };
        let mut close = false;
        Modal::new("reset".into()).show(ctx, |ui| {
            ui.set_width(380.);
            ui.heading(heading);
            ui.label(cleared);
            ui.horizontal(|ui| {
                if primary(ui, "Reset").clicked() {
                    self.producer.reset_keys();
                    if reset == Reset::Everything {
                        self.restore_defaults(ctx);
                    }
                    close = true;
                }
                close |=
                    ui.ink_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if close {
            self.keys = KeyEditor::default();
        }
    }
    /// Playback keys go on behind a panel, unless something there has the keyboard.
    fn transport_keys(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let command = ctx
            .input(|i| Chord::read(&i.events))
            .and_then(|c| self.binding(c))
            .filter(|c| c.row().scope == Scope::Transport);
        if let Some(command) = command
            && self.pressed(ctx, command)
        {
            self.run_command(ctx, command);
        }
    }

    pub(crate) fn shortcuts(&mut self, ctx: &Context) {
        if self.recording.open
            || self.projects.open
            || self.pending.is_some()
            || self.error.is_some()
            || self.question.is_some()
            || self.file_job.as_ref().is_some_and(|j| j.reading)
        {
            return;
        }
        if self.palette.open {
            return;
        }
        // Beside the arrangement the browser is a panel, and the studio keeps its keys.
        if self.browser_covers(ctx) || self.mix.open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.library.open = false;
                self.mix.open = false;
            }
            self.transport_keys(ctx);
            return;
        }
        if self.settings_open && (self.keys.recording.is_some() || self.keys.reset.is_some()) {
            return;
        }
        let key = ctx.input(|i| Chord::read(&i.events));
        let command = key.and_then(|c| self.binding(c));
        if command == Some(Command::Settings) {
            self.settings_open = !self.settings_open;
            return;
        }
        if self.settings_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.settings_open = false;
            }
            self.transport_keys(ctx);
            return;
        }
        if self.prompt_keys(ctx) {
            return;
        }
        if self.history.versions.open
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.history.versions.open = false;
            return;
        }
        let focused = ctx.wants_keyboard_input();
        let song_text = song_text(ctx);
        if let Some(cmd) = command {
            use Command::*;
            let chord = key.unwrap();
            let global = cmd.row().scope == Scope::Global;
            // A focused button or slider keeps only its own keys.
            let typing = typing::field(ctx).is_some();
            let held = chord.command || cmd == Suggest && chord.alt;
            let own = matches!(chord.key, Key::Space | Key::Tab) && !held;
            if (typing || focused && own)
                && !(held
                    && (global || song_text && matches!(cmd, Undo | Redo | AltRedo | Suggest)))
            {
                return;
            }
            // Consume before egui's TextEdit sees Undo, otherwise both histories move.
            self.pressed(ctx, cmd);
            self.run_command(ctx, cmd);
            return;
        }
        if !focused
            && !self.clipboard_keys(ctx)
            && !self.selection_keys(ctx)
            && cfg!(target_os = "macos")
            && ctx.input(|i| i.key_pressed(Key::Backspace))
        {
            self.delete_selection()
        }
    }
    pub(super) fn run_command(&mut self, ctx: &Context, cmd: Command) {
        use Command::*;
        match cmd {
            Settings => self.settings_open = true,
            Palette => self.palette.open = true,
            History => {
                self.history.versions.open ^= true;
                self.history.versions.flush();
            }
            Sidebar => self.toggle_sidebar(),
            Producer => {
                self.workspace.browser = false;
                self.show_producer = true;
                self.focus_prompt = true;
            }
            Threads => self.open_threads(),
            NewThread => self.queue(Action::NewThread(self.project_index())),
            Close => self.queue(Action::CloseProject),
            Fork => self.queue(Action::Fork),
            Next | Previous => {
                let n = self.project_count();
                self.queue(Action::SwitchProject(
                    (self.project_index() + if cmd == Previous { n - 1 } else { 1 }) % n,
                ))
            }
            Projects => self.projects.open = true,
            New => self.queue(Action::New),
            Open => self.queue(Action::Open),
            Save => self.queue(Action::Save),
            SaveAs => self.queue(Action::SaveAs),
            Undo => self.queue(Action::Undo),
            Redo | AltRedo => self.queue(Action::Redo),
            Import => self.queue(Action::Import),
            Export => self.queue(Action::Wav),
            Duplicate => self.duplicate(),
            Play => self.play(),
            Stop => self.stop(),
            Follow => self.follow = !self.follow,
            Listen => self.listen_selection(false),
            Loop => self.listen_selection(true),
            Suggest => self.suggest_now(ctx),
            Delete => self.delete_selection(),
            Split => self.split_selection(),
            Find => ctx.data_mut(|d| d.insert_temp(Id::new("find-song"), true)),
            Record => self.record_now(),
            LoopToggle => self.project.repeat ^= true,
            Metronome => self.metronome.on ^= true,
            BarBack | BarOn => {
                let meter = &self.project.meter;
                let bar = meter.bar_at(self.beat);
                // Going back first returns to the start of this bar.
                let inside = self.beat - meter.bar_start(bar) > 0.25;
                let to = match cmd {
                    BarOn => bar + 1,
                    _ if inside => bar,
                    _ => bar.saturating_sub(1).max(1),
                };
                self.seek(meter.bar_start(to).min(MAX_BEATS));
            }
            CueBack | CueOn => {
                let cues = self.project.cues.iter().filter(|c| !c.lyric);
                let starts = cues.map(|c| c.start);
                let to = if cmd == CueOn {
                    starts
                        .filter(|&b| b > self.beat + 0.01)
                        .min_by(f32::total_cmp)
                } else {
                    let before = starts.filter(|&b| b < self.beat - 0.25);
                    Some(before.max_by(f32::total_cmp).unwrap_or(0.))
                };
                if let Some(beat) = to {
                    self.seek(beat);
                }
            }
            Mute | Solo => {
                let ids = self.tracks_with(self.track);
                let tracks = &mut self.project.tracks;
                let Some(t) = tracks.get(self.track) else {
                    return;
                };
                let on = if cmd == Mute { !t.mute } else { !t.solo };
                for i in ids {
                    let t = &mut tracks[i];
                    *(if cmd == Mute {
                        &mut t.mute
                    } else {
                        &mut t.solo
                    }) = on;
                }
            }
            AddTrack => ctx.data_mut(|d| d.insert_temp(Id::new("add track"), true)),
            ZoomIn => self.zoom_by = Some(1.4),
            ZoomOut => self.zoom_by = Some(1. / 1.4),
            ZoomFit => self.zoom_by = Some(0.),
            ZoomSelection => self.zoom_to_selection(),
            DrawNotes if self.dock == Dock::Automation => self.lane.pencil ^= true,
            DrawNotes => self.pen.toggle(Pen::Draw),
            PaintNotes => self.pen.toggle(Pen::Paint),
            EraseNotes => self.pen.toggle(Pen::Erase),
            ShowEditor => self.show_dock(Dock::Editor),
            ShowMixer => self.show_dock(Dock::Mixer),
            ShowAutomation => self.show_dock(Dock::Automation),
            ShowCues => self.show_dock(Dock::Cues),
            ShowRack => self.show_dock(Dock::Rack),
            Teleprompter => self.prompt.open ^= true,
            Rename => ctx.data_mut(|d| d.insert_temp(Id::new("rename song"), true)),
            IdeaListen => self.toggle_idea(),
            IdeaBack => self.cycle_idea(-1),
            IdeaOn => self.cycle_idea(1),
        }
    }
    fn show_dock(&mut self, dock: Dock) {
        self.dock = dock;
        self.panes.collapsed = false;
    }
}

/// Whether lyrics or notes of the song are being typed.
fn song_text(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Id>(Id::new("song text focus")))
        .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

#[test]
fn every_command_has_its_own_name_and_keys() {
    for (i, a) in ALL.iter().enumerate() {
        assert!(a.command == Command::all().nth(i).unwrap());
        for b in &ALL[i + 1..] {
            assert!(a.id != b.id && a.keys != b.keys, "{} and {}", a.id, b.id);
        }
    }
    let on_mac = |row: &Row| mac(row.command).unwrap_or(row.keys);
    for (i, a) in ALL.iter().enumerate() {
        assert!(
            ALL[i + 1..].iter().all(|b| on_mac(a) != on_mac(b)),
            "{}",
            a.id
        );
        let keys = on_mac(a);
        let system = [Key::Space, Key::H, Key::Tab, Key::Q, Key::M].contains(&keys.key);
        assert!(
            !(system && keys.command && !keys.shift),
            "{} is taken",
            a.id
        );
    }
    // Names that saved key bindings already use.
    for id in [
        "Play or pause",
        "Duplicate",
        "Import audio",
        "Follow playhead",
    ] {
        assert!(ALL.iter().any(|row| row.id == id), "{id}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_keys_type_nothing_unless_someone_is_typing() {
        let ctx = Context::default();
        let s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let kept = |key, modifiers| {
            let mut raw = RawInput {
                events: vec![
                    Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                    Event::Text("π".into()),
                ],
                ..Default::default()
            };
            s.option_text(&ctx, &mut raw);
            raw.events.len() == 2
        };
        assert!(!kept(Key::P, Modifiers::ALT));
        assert!(kept(Key::G, Modifiers::ALT) && kept(Key::M, Modifiers::NONE));
        // The field someone types in keeps every letter.
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut String::new()).request_focus();
            });
        });
        assert!(typing::field(&ctx).is_some() && kept(Key::P, Modifiers::ALT));
    }

    const GUIDE: &str = include_str!("../../docs/guide.md");

    #[test]
    fn the_guide_lists_every_shortcut_and_import() {
        let table = GUIDE
            .split("### Shortcuts")
            .nth(1)
            .and_then(|s| s.split("\n### ").next())
            .unwrap();
        for Row {
            id: name,
            keys: chord,
            ..
        } in ALL
        {
            let keys = chord
                .display()
                .replace("Cmd+", "Ctrl+")
                .replace("Option+", "Alt+")
                .replace("Comma", ",");
            assert!(table.contains(&format!("**{keys}**")), "{name}: {keys}");
        }
        let imports = GUIDE.lines().find(|l| l.starts_with("| Import |")).unwrap();
        for kind in crate::studio::library::PLAYABLE {
            let kind = kind.to_uppercase();
            assert!(
                imports
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == kind),
                "{kind}"
            );
        }
    }
}
