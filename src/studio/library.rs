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
    filter: Option<String>,
    matches: Vec<usize>,
    local: Vec<bool>,
    pending: Option<Fetch>,
    preview: Option<Preview>,
    error: String,
}
struct Preview {
    index: usize,
    song: Project,
    cursor: f32,
    playing: bool,
}
impl Preview {
    fn new(index: usize, sample: Arc<Sample>) -> Result<Self> {
        let mut song = Project {
            bpm: 60.,
            repeat: false,
            ..Default::default()
        };
        files::add_sample(&mut song, "Preview", sample, 0.)?;
        Ok(Self {
            index,
            song,
            cursor: 0.,
            playing: false,
        })
    }
    fn duration(&self) -> f32 {
        self.song.samples[0].seconds()
    }
    fn transport(&mut self, player: &audio::Player, play: bool) {
        let end = self.duration();
        if play && self.cursor >= end {
            self.cursor = 0.;
        }
        if play {
            player.start_song(self.song.clone(), self.cursor, true, Some(end));
        } else if self.playing {
            player.update(&self.song, self.cursor, false);
        }
        self.playing = play;
    }
    fn tick(&mut self, player: &audio::Player, ctx: &Context) {
        if !self.playing {
            return;
        }
        let (beat, _, ended, failed) = player.status();
        let end = self.duration();
        self.cursor = player
            .audible_position()
            .map_or(beat, |(b, t)| b + t as f32)
            .min(end);
        if ended || failed {
            self.playing = false;
            self.cursor = if failed { 0. } else { end };
        } else {
            ctx.request_repaint();
        }
    }
}
impl Library {
    pub(super) fn example(&mut self) {
        self.open = true;
        let index = RECORDINGS.iter().position(|r| r.id == "guitar-e3").unwrap();
        if let Ok(sample) = sample_sources::load(&RECORDINGS[index], &|| false)
            && let Ok(mut preview) = Preview::new(index, sample)
        {
            preview.cursor = preview.duration() * 0.31;
            self.preview = Some(preview);
        }
    }
    fn deck(&mut self, ui: &mut Ui, player: Option<&audio::Player>, blocked: bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 8., BASE);
        let Some(preview) = &mut self.preview else {
            centered_text(
                p,
                r.center(),
                "Choose a sound to preview its waveform",
                bold(13.),
                DIM,
            );
            return;
        };
        let button = Rect::from_center_size(r.left_center() + vec2(30., 0.), Vec2::splat(36.));
        let hit = ui.interact(button, ui.id().with("preview transport"), Sense::click());
        let label = if preview.playing {
            "Pause sample"
        } else {
            "Play sample"
        };
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !blocked, label));
        let face = key_face(p, button, &hit, if blocked { BORDER } else { MINT }, false);
        icon(
            p,
            face.center(),
            if preview.playing {
                Icon::Pause
            } else {
                Icon::Play
            },
            BASE,
        );
        let wave = Rect::from_min_max(r.min + vec2(62., 31.), r.max - vec2(14., 8.));
        let sample = &preview.song.samples[0];
        let duration = preview.duration();
        let x = wave.left() + wave.width() * preview.cursor / duration;
        super::thread_browser::clipped(
            p,
            pos2(wave.left(), r.top() + 17.),
            wave.width() - 128.,
            RECORDINGS[preview.index].name,
            bold(13.),
            FG,
        );
        text(
            p,
            pos2(wave.right(), r.top() + 17.),
            Align2::RIGHT_CENTER,
            format!("{:.2} / {:.2} s", preview.cursor, duration),
            12.,
            DIM,
        );
        let bars = (wave.width() / 3.) as usize;
        let frames = sample.frames.len();
        let drift = brand_phase(ui.ctx(), Id::new("preview waveform"));
        for j in 0..bars {
            let peak = sample.peak(j * frames / bars, (j + 1) * frames / bars);
            let t = (j as f32 + 0.5) / bars as f32;
            let mid = pos2(wave.left() + wave.width() * t, wave.center().y);
            let color = brand((t - drift).abs());
            p.rect_filled(
                Rect::from_center_size(
                    mid,
                    vec2(2., (peak.sqrt().min(1.) * wave.height()).max(2.)),
                ),
                1.,
                if mid.x <= x {
                    color
                } else {
                    color.lerp_to_gamma(BORDER, 0.58)
                },
            );
        }
        p.vline(x, wave.y_range(), Stroke::new(1.3_f32, FG));
        let seek = ui
            .interact(
                wave,
                ui.id().with("sample position"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let toggle = hit.on_hover_text(label).clicked()
            || (!ui.ctx().wants_keyboard_input()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)));
        if !blocked && let Some(player) = player {
            if toggle {
                preview.transport(player, !preview.playing);
            }
            if (seek.clicked() || seek.dragged())
                && let Some(pos) = seek.interact_pointer_pos()
            {
                preview.cursor = ((pos.x - wave.left()) / wave.width()).clamp(0., 1.) * duration;
                if preview.playing {
                    preview.transport(player, preview.cursor < duration);
                }
            }
        }
    }
}
struct Fetch {
    _token: Arc<()>,
    index: usize,
    add: bool,
    project: u64,
    beat: f32,
    result: Receiver<Result<Arc<Sample>>>,
}
impl Studio {
    pub(super) fn sample_window(&mut self, ctx: &Context) {
        if self.playing || self.recording.open || self.workspace.switched {
            self.library.preview = None;
        }
        if !self.library.open {
            if let Some(mut preview) = self.library.preview.take()
                && let Some(p) = &self.player
            {
                preview.transport(p, false);
            }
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
        if let Some(preview) = &mut lib.preview
            && let Some(player) = &self.player
        {
            preview.tick(player, ctx);
        }
        let mut open = true;
        let mut pick = None;
        studio_window(ctx, "Sample library", &mut open, 496., |ui| {
            ui.add(input_box(
                TextEdit::singleline(&mut lib.query)
                    .desired_width(f32::INFINITY)
                    .hint_text(
                        RichText::new("Search instruments, notes or collections").color(DIM),
                    ),
                true,
            ));
            lib.deck(
                ui,
                self.player.as_ref(),
                self.playing || self.recording.open,
            );
            let q = lib.query.trim().to_lowercase();
            if lib.filter.as_ref() != Some(&q) {
                lib.matches = RECORDINGS
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| {
                        q.split_whitespace()
                            .all(|word| {
                                r.tags.contains(word)
                                    || r.id.contains(word)
                                    || r.name.to_lowercase().contains(word)
                                    || r.source.to_lowercase().contains(word)
                            })
                            .then_some(i)
                    })
                    .collect();
                lib.filter = Some(q);
            }
            let rows = &lib.matches;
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
                .max_height((ctx.screen_rect().height() - 295.).clamp(100., 320.))
                .auto_shrink([false, false])
                .show_rows(ui, 46., rows.len(), |ui, range| {
                    for &i in &rows[range] {
                        let r = &RECORDINGS[i];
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
                                ui.scope(|ui| {
                                    let selected = lib.preview.as_ref().filter(|v| v.index == i);
                                    let preview = if busy {
                                        "Loading…"
                                    } else if selected.is_some_and(|v| v.playing) {
                                        "Pause"
                                    } else if lib.local[i] {
                                        "Preview"
                                    } else {
                                        "Get & play"
                                    };
                                    if ui
                                        .add(
                                            InkButton::selectable(selected.is_some(), preview)
                                                .frame_when_inactive(true)
                                                .min_size(vec2(92., 28.)),
                                        )
                                        .on_hover_text("Preview while the transport is stopped")
                                        .clicked()
                                        && !busy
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
            if let Some(mut preview) = lib.preview.take()
                && let Some(p) = &self.player
            {
                preview.transport(p, false);
            }
            return;
        }
        if let Some((index, add)) = pick {
            lib.error.clear();
            if lib.pending.as_ref().is_some_and(|job| job.add) {
                return;
            }
            if !add && (self.playing || self.recording.open) {
                lib.error = "Pause playback to preview a sample.".into();
                return;
            }
            if !add
                && let Some(preview) = &mut lib.preview
                && let Some(player) = &self.player
            {
                if preview.index == index {
                    lib.pending = None;
                    preview.transport(player, !preview.playing);
                    return;
                }
                preview.transport(player, false);
            }
            let (tx, result) = mpsc::channel();
            let wake = ctx.clone();
            let token = Arc::new(());
            let alive = Arc::downgrade(&token);
            std::thread::spawn(move || {
                let _ = tx.send(sample_sources::load(&RECORDINGS[index], &|| {
                    alive.strong_count() == 0
                }));
                wake.request_repaint();
            });
            lib.pending = Some(Fetch {
                _token: token,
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
        } else if !self.playing && !self.recording.open {
            match Preview::new(job.index, sample) {
                Ok(mut preview) => {
                    self.open_player();
                    if let Some(player) = &self.player {
                        preview.transport(player, true);
                        self.library.preview = Some(preview);
                        ctx.request_repaint();
                    }
                }
                Err(e) => self.library.error = e.to_string(),
            }
        }
    }
}
