//! Name a track's effects to use them again, and rename saved ones.

use super::*;

/// The name being typed.
pub(super) struct Naming {
    name: String,
    task: Task,
}
enum Task {
    /// The effects, and how many VST 3 plug-ins the track has beside them.
    Save(Box<ChannelFx>, usize),
    Rename(PathBuf),
}
fn folder() -> Result<PathBuf> {
    let home = std::env::home_dir().context("Home directory unavailable")?;
    Ok(home.join(".vibe/presets"))
}
/// A name that can also be a file's, on every system.
fn clean(name: &str) -> String {
    let plain = |c: char| match c {
        c if c.is_alphanumeric() || " -_&+'()".contains(c) => c,
        _ => ' ',
    };
    let name: String = name.chars().map(plain).take(60).collect();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn write(folder: &Path, name: &str, fx: &ChannelFx) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let data = serde_json::to_vec_pretty(fx)?;
    files::atomic(&folder.join(format!("{name}.json")), |file| {
        use std::io::Write;
        Ok(file.write_all(&data)?)
    })
}

impl Naming {
    pub fn rename(name: &str, path: PathBuf) -> Self {
        Self {
            name: name.into(),
            task: Task::Rename(path),
        }
    }
}
impl Studio {
    pub(super) fn save_preset(&mut self) -> Result<()> {
        let t = self
            .project
            .tracks
            .get(self.track)
            .context("Select a track first")?;
        let vst = t.inserts.len();
        ensure!(
            !t.fx.is_default(),
            "{}",
            if vst > 0 {
                format!(
                    "{} has only VST 3 effects, which a preset can’t hold",
                    t.name
                )
            } else {
                format!("{} has no effects to save", t.name)
            }
        );
        self.library.naming = Some(Naming {
            name: clean(&t.name),
            task: Task::Save(Box::new(t.fx.clone()), vst),
        });
        Ok(())
    }
    pub(super) fn name_preset(&mut self, ctx: &Context) {
        let Some(naming) = &mut self.library.naming else {
            return;
        };
        let (heading, now) = match &naming.task {
            Task::Save(..) => ("Save effects", None),
            Task::Rename(path) => ("Rename preset", path.file_stem()),
        };
        let now = now.map(|s| s.to_string_lossy().into_owned());
        let mut open = true;
        let mut submit = false;
        let name = clean(&naming.name);
        let saved = self.library.found.as_ref().map_or(&[][..], |f| &f.presets);
        let taken = saved
            .iter()
            .any(|p| p.0.to_lowercase() == name.to_lowercase());
        let own = now
            .as_ref()
            .is_some_and(|n| n.to_lowercase() == name.to_lowercase());
        studio_window(ctx, heading, &mut open, 320., |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.add_space(4.);
            let field = ui.add(input_box(
                TextEdit::singleline(&mut naming.name)
                    .hint_text(RichText::new("Name").color(DIM))
                    .char_limit(60)
                    .desired_width(302.),
                false,
            ));
            if ui.memory(|m| m.focused().is_none()) && !field.lost_focus() {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if let Task::Save(_, vst @ 1..) = &naming.task {
                let plugs = if *vst == 1 {
                    "The VST 3 plug-in on this track isn’t".into()
                } else {
                    format!("The {vst} VST 3 plug-ins on this track aren’t")
                };
                ui.add(
                    Label::new(RichText::new(format!("{plugs} part of the preset.")).color(DIM))
                        .wrap(),
                );
            }
            if taken && !own {
                label(ui, "There is a preset with this name.");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Renaming never replaces another preset.
                let replaces = taken && !own;
                let ready = !name.is_empty() && !(replaces && now.is_some());
                let save = InkButton::new(if replaces && now.is_none() {
                    "Replace"
                } else {
                    "Save"
                })
                .min_size(vec2(72., 32.));
                submit = ui.add_enabled(ready, save).clicked() || ready && !replaces && enter;
            });
        });
        if submit {
            let task = self.library.naming.take().unwrap().task;
            let result = folder().and_then(|folder| match task {
                Task::Save(fx, _) => write(&folder, &name, &fx),
                Task::Rename(path) => {
                    let to = path.with_file_name(format!("{name}.json"));
                    Ok(std::fs::rename(&path, to)?)
                }
            });
            match result {
                Ok(()) => self.status = format!("Saved {name} under Effects"),
                Err(e) => self.library.error = e.to_string(),
            }
            self.library.due = None;
        } else if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.library.naming = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_typed_name_becomes_a_file_name() {
        assert_eq!(clean("  Lead / vox: *wide*  "), "Lead vox wide");
        assert_eq!(clean("../../up"), "up");
        assert_eq!(clean("Señor's (dry) 2"), "Señor's (dry) 2");
        let dir = tempfile::tempdir().unwrap();
        let fx = crate::mixer::preset("Vocal");
        write(dir.path(), "One", &fx).unwrap();
        let data = std::fs::read(dir.path().join("One.json")).unwrap();
        assert_eq!(serde_json::from_slice::<ChannelFx>(&data).unwrap(), fx);
    }
}
