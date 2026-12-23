//! Route keyboard commands according to focus and the active editor.

use super::*;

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
                modifiers: m,
                ..
            } => Some(Self {
                key: *key,
                command: m.command || m.ctrl,
                shift: m.shift,
                alt: m.alt,
            }),
            _ => None,
        })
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
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key.name()
        )
    }
}
macro_rules! commands {
    ($($id:ident,$label:literal,$key:ident,$ctrl:literal,$shift:literal;)*)=>{
        #[derive(Clone,Copy,PartialEq,Eq)]
        pub(super) enum Command {$($id,)*}
        const ALL:&[(Command,&str,Chord)]=&[$((Command::$id,$label,Chord{key:Key::$key,command:$ctrl,shift:$shift,alt:false}),)*];
    }
}
commands! {
    Play,"Play or pause",Space,false,false;
    Stop,"Stop and rewind",Home,false,false;
    Follow,"Follow playhead",L,true,false;
    Listen,"Listen to selection",Space,false,true;
    Loop,"Loop selection",Space,true,true;
    Suggest,"Suggest what comes next",Space,true,false;
    Undo,"Undo",Z,true,false;
    Redo,"Redo",Z,true,true;
    AltRedo,"Redo (alternate)",Y,true,false;
    Duplicate,"Duplicate",D,true,false;
    Delete,"Delete selection",Delete,false,false;
    Producer,"Focus Producer",K,true,false;
    Threads,"Find threads",P,true,false;
    NewThread,"New thread",T,true,false;
    Sidebar,"Toggle sidebar",B,true,false;
    History,"Version history",H,true,false;
    Projects,"Browse projects",O,true,true;
    Open,"Open file",O,true,false;
    New,"New project",N,true,false;
    Fork,"Fork project",N,true,true;
    Close,"Close project",W,true,false;
    Next,"Next project",Tab,true,false;
    Previous,"Previous project",Tab,true,true;
    Save,"Save",S,true,false;
    SaveAs,"Save as",S,true,true;
    Import,"Import audio",I,true,false;
    Export,"Export audio",E,true,false;
    Settings,"Settings",Comma,true,false;
    Palette,"Find any action",P,true,true;
}
impl Command {
    pub(super) fn all() -> impl Iterator<Item = Self> {
        ALL.iter().map(|row| row.0)
    }
    pub(super) fn name(self) -> &'static str {
        ALL[self as usize].1
    }
    /// Everyday words for the same thing.
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Play => "start listen hear pause",
            Self::Stop => "halt beginning",
            Self::Follow => "scroll along view auto",
            Self::Suggest => "ghost autocomplete idea continue",
            Self::Producer => "ai chat ask prompt agent",
            Self::Threads => "chats conversations",
            Self::NewThread => "chat conversation ask",
            Self::Sidebar => "thread list column",
            Self::History => "versions revert restore go back",
            Self::Export => "render bounce wav mp3 share download",
            Self::Import => "add file recording sample",
            Self::Fork => "copy duplicate branch take",
            Self::Settings => "preferences options",
            _ => "",
        }
    }
}
#[derive(Default)]
pub(super) struct KeyEditor {
    search: String,
    pub recording: Option<usize>,
    pub error: String,
}
impl Studio {
    pub(super) fn key_hint(&self, command: Command) -> String {
        let (_, name, default) = ALL[command as usize];
        self.producer.key_binding(name, default).display()
    }
    fn binding(&self, chord: Chord) -> Option<Command> {
        ALL.iter()
            .find(|(_, name, default)| self.producer.key_binding(name, *default) == chord)
            .map(|row| row.0)
    }
    pub(super) fn edit_keys(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(input_box(
                TextEdit::singleline(&mut self.keys.search)
                    .desired_width(ui.available_width() - 106.)
                    .hint_text(RichText::new("Find an action or shortcut").color(DIM)),
                true,
            ));
            if ui.ink_button("Reset keys").clicked() {
                self.producer.reset_keys();
                self.keys = KeyEditor::default();
            }
        });
        if let Some(i) = self.keys.recording
            && let Some(chord) = ui.input(|input| Chord::read(&input.events))
        {
            let (cmd, name, default) = ALL[i];
            if chord.key == Key::Escape {
                self.keys.recording = None;
                self.keys.error.clear();
            } else if let Some(other) = self.binding(chord).filter(|c| *c != cmd) {
                self.keys.error = format!("Already assigned to {}", ALL[other as usize].1);
            } else if matches!(
                chord.key,
                Key::Enter
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::F2
            ) || (!chord.command && matches!(chord.key, Key::L | Key::S | Key::Tab))
                || (chord.command
                    && matches!(chord.key, Key::A | Key::C | Key::V | Key::X | Key::F))
            {
                self.keys.error = "Reserved for editing or navigation".into();
            } else {
                self.producer.set_key(name, chord, default);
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
        for (i, &(_, name, default)) in ALL.iter().enumerate() {
            let value = self.producer.key_binding(name, default);
            let text = value.display();
            if !query.is_empty() && !format!("{name} {text}").to_lowercase().contains(&query) {
                continue;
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
                                .min_size(vec2(132., 26.)),
                            )
                            .on_hover_text(format!("Default  {}", default.display()))
                            .clicked()
                        {
                            self.keys.recording = Some(i);
                            self.keys.error.clear();
                        }
                        if value != default && ui.small_button("Reset").clicked() {
                            if let Some(other) = self.binding(default) {
                                self.keys.error =
                                    format!("Already assigned to {}", ALL[other as usize].1)
                            } else {
                                self.producer.set_key(name, default, default);
                                self.keys.error.clear()
                            }
                        }
                    });
                })
            });
        }
    }

    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        if self.recording.open
            || self.projects.open
            || self.pending.is_some()
            || self.error.is_some()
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
            return;
        }
        if self.settings_open && self.keys.recording.is_some() {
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
        let song_text = ctx
            .data(|d| d.get_temp::<Id>(Id::new("song text focus")))
            .is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
        if let Some(cmd) = command {
            use Command::*;
            let global = matches!(
                cmd,
                History
                    | Sidebar
                    | Save
                    | Producer
                    | Threads
                    | NewThread
                    | Close
                    | Fork
                    | Next
                    | Previous
                    | Palette
            );
            if focused
                && !(global && key.unwrap().command
                    || song_text
                        && matches!(cmd, Undo | Redo | AltRedo | Suggest)
                        && key.unwrap().command)
            {
                return;
            }
            // Consume before egui's TextEdit sees Undo, otherwise both histories move.
            let chord = key.unwrap();
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e,Event::Key{key,pressed:true,..} if *key==chord.key))
            });
            self.run_command(ctx, cmd);
            return;
        }
        if !focused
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = include_str!("../../docs/guide.md");

    #[test]
    fn the_guide_lists_every_shortcut_and_import() {
        let table = GUIDE
            .split("### Shortcuts")
            .nth(1)
            .and_then(|s| s.split("\n### ").next())
            .unwrap();
        for (_, name, chord) in ALL {
            let keys = chord
                .display()
                .replace("Cmd+", "Ctrl+")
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
