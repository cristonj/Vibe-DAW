//! Browse the same verified recordings Producer uses. All disk and network work is off the UI thread.
use super::*;
use crate::{
    files::Sample,
    producer::{sample_catalog::RECORDINGS, sample_sources},
};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Library {
    pub open: bool,
    query: String,
    local: Vec<bool>,
    pending: Option<Fetch>,
    error: String,
}
struct Fetch {
    index: usize,
    add: bool,
    project: u64,
    beat: f32,
    result: Receiver<Result<Arc<Sample>>>,
}
impl Studio {
    pub(super) fn sample_window(&mut self, ctx: &Context) {
        if !self.library.open {
            self.library.pending = None;
            self.library.local.clear();
            return;
        }
        let lib = &mut self.library;
        if lib.local.is_empty() {
            let home = std::env::home_dir().map(|h| h.join(".vibe/samples"));
            let cached: std::collections::HashSet<_> = home
                .and_then(|dir| std::fs::read_dir(dir).ok())
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    entry
                        .file_name()
                        .to_str()?
                        .strip_suffix(".audio")
                        .map(str::to_owned)
                })
                .collect();
            lib.local = RECORDINGS
                .iter()
                .map(|r| r.id == "guitar-e3" || cached.contains(r.digest))
                .collect();
        }
        let mut open = true;
        let mut pick = None;
        studio_window(ctx, "Sample library", &mut open, 496., |ui| {
            ui.add(
                TextEdit::singleline(&mut lib.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Search instruments, notes or collections"),
            );
            let q = lib.query.trim().to_lowercase();
            let rows: Vec<_> = RECORDINGS
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    q.split_whitespace().all(|word| {
                        r.tags.contains(word)
                            || r.id.contains(word)
                            || r.name.to_lowercase().contains(word)
                            || r.source.to_lowercase().contains(word)
                    })
                })
                .collect();
            label(
                ui,
                &format!(
                    "{} sounds  ·  Add places a new audio track at the playhead",
                    rows.len()
                ),
            );
            if !lib.error.is_empty() {
                ui.colored_label(AMBER, &lib.error);
            }
            if rows.is_empty() {
                ui.label("No matches. Try guitar, kick or piano.");
            }
            ui.spacing_mut().scroll = style::ScrollStyle::solid();
            ScrollArea::vertical()
                .max_height(390.)
                .auto_shrink([false, false])
                .show_rows(ui, 46., rows.len(), |ui, range| {
                    for &(i, r) in &rows[range] {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    vec2(ui.available_width() - 170., 46.),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.add(Label::new(title(r.name, 14.)).truncate());
                                        ui.add(
                                            Label::new(
                                                RichText::new(r.source).size(11.5).color(DIM),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                                let busy = lib.pending.as_ref().is_some_and(|f| f.index == i);
                                ui.add_enabled_ui(lib.pending.is_none(), |ui| {
                                    let preview = if busy {
                                        "Loading…"
                                    } else if lib.local[i] {
                                        "Preview"
                                    } else {
                                        "Get & play"
                                    };
                                    if ui
                                        .add(InkButton::new(preview).min_size(vec2(92., 28.)))
                                        .on_hover_text("Preview while the transport is stopped")
                                        .clicked()
                                    {
                                        pick = Some((i, false));
                                    }
                                    if ui
                                        .add_enabled(
                                            self.project.tracks.len() < MAX_TRACKS,
                                            InkButton::new("Add"),
                                        )
                                        .on_hover_text(if lib.local[i] {
                                            "Add at playhead"
                                        } else {
                                            "Download and add at playhead"
                                        })
                                        .clicked()
                                    {
                                        pick = Some((i, true));
                                    }
                                });
                            })
                        });
                    }
                });
            label(
                ui,
                "CC0 recordings  ·  Downloads are verified and cached locally.",
            );
        });
        lib.open = open;
        if !open {
            lib.pending = None;
            return;
        }
        if let Some((index, add)) = pick {
            lib.error.clear();
            if !add && self.playing {
                lib.error = "Pause playback to preview a sample.".into();
                return;
            }
            let (tx, result) = mpsc::channel();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(sample_sources::load(&RECORDINGS[index], &|| false));
                wake.request_repaint();
            });
            lib.pending = Some(Fetch {
                index,
                add,
                project: self.workspace.id,
                beat: self.beat,
                result,
            });
        }
        let Some(job) = &lib.pending else { return };
        let sample = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(Ok(s)) => s,
            e => {
                lib.error = match e {
                    Ok(Err(e)) => format!("{e:#}"),
                    _ => "Sample worker stopped".into(),
                };
                lib.pending = None;
                return;
            }
        };
        let job = lib.pending.take().unwrap();
        lib.local[job.index] = true;
        if job.project != self.workspace.id {
            lib.error = "Project changed. Choose the sound again.".into();
            return;
        }
        let name = RECORDINGS[job.index].name;
        if job.add {
            if let Err(e) = files::add_sample(&mut self.project, name, sample, job.beat) {
                lib.error = e.to_string();
                return;
            }
            self.select(self.project.tracks.len() - 1, Some(0));
            self.dock = Dock::Editor;
            self.status = format!("Added {name}");
        } else if !self.playing {
            let mut preview = Project::default();
            if files::add_sample(&mut preview, name, sample, 0.).is_ok() {
                self.open_player();
                if let Some(p) = &self.player {
                    p.update(&preview, 0., true);
                }
            }
        }
    }
}
