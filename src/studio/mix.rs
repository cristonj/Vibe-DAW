//! Render settings stay available between exports in this session.
use super::*;
use crate::work::Progress;
use audio::Format;

const FFMPEG_URL: &str = "https://ffmpeg.org/download.html";

#[derive(Default)]
pub(super) struct MixDialog {
    pub open: bool,
    options: audio::MixOptions,
    ffmpeg: Option<bool>,
    check: Option<Receiver<bool>>,
    was_open: bool,
}
impl Studio {
    fn write_export(
        &mut self,
        label: &str,
        path: PathBuf,
        write: impl FnOnce(&Project, &Path, &Progress) -> Result<()> + Send + 'static,
    ) {
        self.start_export(label, path, move |song, path, progress| {
            write(song, path, progress)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Ok(format!("Exported {name}"))
        });
    }
    pub(super) fn export_exchange(&mut self) {
        let dialog = dialog("DAWproject", "dawproject", &self.project.name);
        self.ask_path(dialog, |s, path| {
            s.write_export("DAWproject", path, files::exchange::write);
            Ok(())
        });
    }
    pub(super) fn mix_window(&mut self, ctx: &Context) {
        if !self.mix.open {
            self.mix.was_open = false;
            self.mix.check = None;
            return;
        }
        if !self.mix.was_open {
            self.mix.was_open = true;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(audio::ffmpeg().is_some());
            });
            self.mix.check = Some(rx);
        }
        if let Some(rx) = &self.mix.check {
            match rx.try_recv() {
                Ok(found) => {
                    self.mix.ffmpeg = Some(found);
                    self.mix.check = None;
                    if !found && self.mix.options.format.needs_ffmpeg() {
                        self.mix.options.format = Format::Wav;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.mix.check = None;
                }
            }
        }
        let missing_ffmpeg = self.mix.ffmpeg == Some(false);
        let mut open = true;
        let mut export = false;
        let m = &mut self.mix.options;
        studio_window(ctx, "Export audio", &mut open, 490., |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 8.);
            ui.horizontal_wrapped(|ui| {
                for f in Format::ALL {
                    let enabled = !(missing_ffmpeg && f.needs_ffmpeg());
                    let hit = ui.add_enabled_ui(enabled, |ui| tab(ui, f.label(), m.format == f));
                    if hit.inner.clicked() {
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
            if missing_ffmpeg {
                ui.horizontal(|ui| {
                    label(ui, "MP3, AAC, Opus and Vorbis need FFmpeg");
                    if ui.ink_small_button("Get FFmpeg").clicked() {
                        let _ = webbrowser::open(FFMPEG_URL);
                    }
                });
            }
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
                    let can_export =
                        !self.exports.busy() && !(missing_ffmpeg && m.format.needs_ffmpeg());
                    export = ui
                        .add_enabled_ui(can_export, |ui| primary(ui, "Choose file…"))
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
                s.write_export(options.format.label(), path, move |p, path, progress| {
                    options.export(p, path, progress)
                });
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

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;

    #[test]
    fn missing_ffmpeg_disables_only_lossy_formats_and_explains_why() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        s.mix.open = true;
        s.mix.was_open = true;
        s.mix.ffmpeg = Some(false);
        let mut run = |s: &mut Studio, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                    events,
                    ..Default::default()
                },
                |ctx| s.update(ctx, &mut frame),
            )
        };
        run(&mut s, vec![]);
        let out = run(&mut s, vec![]);
        let find = |out: &FullOutput, text: &str| {
            out.shapes.iter().find_map(|sh| match &sh.shape {
                Shape::Text(t) if t.galley.text() == text => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
        };
        assert!(find(&out, "MP3, AAC, Opus and Vorbis need FFmpeg").is_some());
        assert!(find(&out, "Get FFmpeg").is_some());
        let mut click = |s: &mut Studio, pos: Pos2| {
            for pressed in [true, false] {
                run(
                    s,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            run(s, vec![]);
        };
        // Native FLAC and AIFF stay clickable; FFmpeg-only MP3 stays disabled.
        click(&mut s, find(&out, "FLAC").unwrap());
        assert_eq!(s.mix.options.format, Format::Flac);
        click(&mut s, find(&out, "AIFF").unwrap());
        assert_eq!(s.mix.options.format, Format::Aiff);
        click(&mut s, find(&out, "MP3").unwrap());
        assert_eq!(s.mix.options.format, Format::Aiff);
    }
}
