//! Render settings stay available between exports in this session.
use super::*;
use audio::Format;
#[derive(Default)]
pub(super) struct MixDialog {
    pub open: bool,
    options: audio::MixOptions,
}
impl Studio {
    fn write_export(
        &mut self,
        path: PathBuf,
        write: impl FnOnce(&Project, &Path) -> Result<()> + Send + 'static,
    ) {
        if self.exporting.is_some() {
            self.status = "Finish the current export first".into();
            return;
        }
        let song = self.project.clone();
        let (tx, rx) = mpsc::channel();
        self.exporting = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(write(&song, &path).map(|_| format!("Exported · {}", path.display())));
        });
    }
    pub(super) fn export_exchange(&mut self) {
        let dialog = dialog("DAWproject", "dawproject", &self.project.name);
        self.ask_path(dialog, |s, path| {
            s.write_export(path, files::exchange::write);
            Ok(())
        });
    }
    pub(super) fn mix_window(&mut self, ctx: &Context) {
        if !self.mix.open {
            return;
        }
        let mut open = true;
        let mut export = false;
        let m = &mut self.mix.options;
        studio_window(ctx, "Export audio", &mut open, 490., |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 8.);
            ui.horizontal_wrapped(|ui| {
                for f in Format::ALL {
                    if tab(ui, f.label(), m.format == f).clicked() {
                        m.format = f;
                        if !f.rates().contains(&m.rate) {
                            m.rate = 48000;
                        }
                        if f != Format::Wav {
                            m.bits = m.bits.min(24);
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Channels");
                for (mono, s) in [(false, "Stereo"), (true, "Mono")] {
                    if tab(ui, s, m.mono == mono).clicked() {
                        m.mono = mono;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Sample rate");
                for &rate in m.format.rates() {
                    if tab(ui, &format!("{} kHz", rate as f32 / 1000.), m.rate == rate).clicked() {
                        m.rate = rate;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if m.format.lossy() {
                    ui.label("Bitrate");
                    let max = if m.mono && m.format == Format::Vorbis {
                        192
                    } else {
                        320
                    };
                    m.kbps = m.kbps.min(max);
                    for kbps in [96, 128, 192, 256, 320].into_iter().filter(|b| *b <= max) {
                        if tab(ui, &format!("{kbps}k"), m.kbps == kbps).clicked() {
                            m.kbps = kbps;
                        }
                    }
                    ui.label("kb/s");
                } else {
                    ui.label("Bit depth");
                    for (bits, s) in [(16, "16-bit"), (24, "24-bit"), (32, "32-bit float")] {
                        if (bits != 32 || m.format == Format::Wav)
                            && tab(ui, s, m.bits == bits).clicked()
                        {
                            m.bits = bits;
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(format!("Full mix · .{}", m.format.ext()));
                label(ui, &format!("≈ {}", file_size(m.bytes(&self.project))));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    export = ui
                        .add_enabled_ui(self.exporting.is_none(), |ui| {
                            button(ui, "Choose file…", MINT)
                        })
                        .inner
                        .clicked();
                });
            });
            let credits = &self.project.credits;
            if !credits.is_empty() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Sample credits");
                    if ui.ink_button("Copy").clicked() {
                        ui.ctx().copy_text(credits.join("\n"));
                    }
                });
                label(
                    ui,
                    "Publish these with the song. Their licenses ask for it.",
                );
                egui::ScrollArea::vertical().max_height(96.).show(ui, |ui| {
                    for line in credits {
                        ui.add(egui::Label::new(line).wrap());
                    }
                });
            }
        });
        let options = *m;
        if export {
            let dialog = dialog(m.format.label(), m.format.ext(), &self.project.name);
            self.ask_path(dialog, move |s, path| {
                s.write_export(path, move |p, path| options.export(p, path));
                s.mix.open = false;
                Ok(())
            });
        }
        self.mix.open = open;
    }
}
/// Counted the way this system's file manager counts.
pub(super) fn file_size(bytes: u64) -> String {
    let unit = if cfg!(windows) { 1024. } else { 1000. };
    let mb = bytes as f64 / (unit * unit);
    match mb {
        _ if mb >= unit => format!("{:.1} GB", mb / unit),
        _ if mb >= 9.95 => format!("{mb:.0} MB"),
        _ => format!("{:.1} MB", mb.max(0.1)),
    }
}
