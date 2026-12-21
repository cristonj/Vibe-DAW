//! Route keyboard commands according to focus and the active editor.

use super::*;

impl Studio {
    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        if self.recording.open
            || self.projects.open
            || self.pending.is_some()
            || self.error.is_some()
            || self.file_job.as_ref().is_some_and(|j| j.reading)
        {
            return;
        }
        if self.prompt_keys(ctx) {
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
}
