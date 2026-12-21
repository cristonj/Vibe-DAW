use super::*;
use crate::{audio, dsp::analysis, edit, model::*};
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
type Work = anyhow::Result<Output>;
enum Output {
    Edit(Box<Project>, String),
    Spectrum(Option<u64>, [f32; 10], Option<(String, Option<f32>)>),
}
#[derive(Default)]
pub(crate) struct Panel {
    pub(crate) instrument: Option<u64>,
    pub(crate) zone: usize,
    pub(crate) source: usize,
    pub(super) effects: Option<Option<u64>>,
    pub(super) clipboard: Option<ChannelFx>,
    pub(super) spectrum: Option<[f32; 10]>,
    pub(super) master_spectrum: Option<[f32; 10]>,
    pub(super) levels: Option<(String, Option<f32>)>,
    pub(super) target: bool,
    progress: Arc<AtomicUsize>,
    job: Option<(String, Project, Receiver<Work>)>,
}
impl Studio {
    fn worker(&mut self, name: &str, f: impl FnOnce(Project) -> Work + Send + 'static) {
        let panel = &mut self.inserts.panel;
        if panel.job.is_some() {
            self.status = "Finish the current render first".into();
            return;
        }
        panel.progress.store(0, Ordering::Relaxed);
        let p = self.project.clone();
        let (tx, rx) = mpsc::channel();
        panel.job = Some((name.into(), p.clone(), rx));
        std::thread::spawn(move || {
            let _ = tx.send(f(p));
        });
    }
    pub(crate) fn instrument_job(
        &mut self,
        f: impl FnOnce(&mut Project) -> anyhow::Result<String> + Send + 'static,
    ) {
        self.worker("Preparing sampler", move |mut p| {
            let msg = f(&mut p)?;
            p.validate()?;
            Ok(Output::Edit(Box::new(p), msg))
        });
    }
    pub(super) fn render_channel(&mut self, i: usize, freeze: bool) {
        let progress = self.inserts.panel.progress.clone();
        self.worker(
            if freeze {
                "Freezing track"
            } else {
                "Bouncing audio"
            },
            move |mut p| {
                let report = || {
                    progress.fetch_add(4096, Ordering::Relaxed);
                    false
                };
                let msg = if freeze {
                    let frames = audio::render_track(&p, i, &report)?;
                    edit::freeze(&mut p, i, frames)?
                } else {
                    let frames =
                        audio::render_range(&p, 0., p.beats(), Some(&[i]), false, &report)?;
                    let name = format!("{} bounce", p.tracks[i].name);
                    edit::bounce(&mut p, &[i], &name, 0., frames)?
                };
                p.validate()?;
                Ok(Output::Edit(Box::new(p), msg))
            },
        );
    }
    pub(super) fn show_effects(&mut self, i: Option<usize>) {
        self.inserts.panel.effects = Some(i.map(|i| self.project.tracks[i].channel_id()));
        if i.is_some() {
            self.inserts.panel.spectrum = None;
        }
        self.analyze(i, false);
    }
    pub(super) fn measure(&mut self) {
        self.inserts.panel.effects = Some(None);
        self.analyze(None, true);
    }
    pub(super) fn analyze(&mut self, i: Option<usize>, full: bool) {
        self.worker(
            if full {
                "Measuring loudness"
            } else {
                "Rendering spectrum"
            },
            move |p| {
                let end = if full { p.beats() } else { p.beats().min(16.) };
                let frames = audio::render_range(
                    &p,
                    0.,
                    end,
                    i.as_ref().map(std::slice::from_ref),
                    i.is_none(),
                    &|| false,
                )?;
                let levels = full.then(|| {
                    let l = analysis::levels(&frames, 48000);
                    let fmt =
                        |v: Option<f32>| v.map_or_else(|| "silent".into(), |v| format!("{v:.1}"));
                    (
                        format!("{} LUFS    {} dBTP", fmt(l.lufs), fmt(l.true_peak_dbfs)),
                        l.lufs,
                    )
                });
                Ok(Output::Spectrum(
                    i.map(|j| p.tracks[j].channel_id()),
                    analysis::spectrum(&frames, 48000),
                    levels,
                ))
            },
        );
    }
    pub(crate) fn channel_windows(&mut self, ctx: &Context) {
        if self.capture_target("master-effects") {
            self.inserts.panel.effects = Some(None);
        }
        if self.capture_target("keyswitches") {
            let t = &mut self.project.tracks[0];
            if let Ok(slot) = serde_json::from_value::<crate::plugins::Slot>(
                serde_json::json!({"name":"Strings","uid":"a".repeat(32),"instrument":true,"bypass":true,"settings":[]}),
            ) {
                t.inserts.push(slot);
                t.keyswitches.push(Keyswitch {
                    articulation: Articulation::Staccato,
                    pitch: 24,
                });
                self.inserts.panel.instrument = Some(t.channel_id());
            }
        }
        // Demonstrate both editors with audio from the built-in capture song.
        if (self.capture_target("effects")
            || self.capture_target("instrument")
            || self.capture_target("slice-sampler"))
            && let Ok(frames) =
                audio::render_range(&self.project, 0., 2., Some(&[0]), false, &|| false)
        {
            let id = self.project.tracks[0].channel_id();
            if self.capture_target("effects") {
                self.project.tracks[0].fx = super::effects::preset("Vocal");
                self.inserts.panel.effects = Some(Some(id));
                self.inserts.panel.spectrum = Some(analysis::spectrum(&frames, 48000));
            } else if self.capture_target("slice-sampler") {
                if edit::bounce(
                    &mut self.project,
                    &[0],
                    "Electric piano with a long improvised introduction",
                    0.,
                    frames,
                )
                .is_ok()
                {
                    self.inserts.panel.instrument =
                        self.project.tracks.last().map(Track::channel_id);
                }
            } else if let Ok(sample) = crate::files::Sample::from_frames(frames, 48000) {
                let j = self.project.samples.len();
                self.project.samples.push(sample);
                let _ = edit::sampler(&mut self.project, 0, "Sampler", &[(j, 60)]);
                self.inserts.panel.instrument = Some(id);
            }
        }
        let panel = &mut self.inserts.panel;
        if let Some((title, original, rx)) = &panel.job {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    Window::new(title)
                        .resizable(false)
                        .collapsible(false)
                        .show(ctx, |ui| {
                            let frames = panel.progress.load(Ordering::Relaxed);
                            if frames > 0 {
                                let total =
                                    original.clock().seconds(original.beats() as f64) * 48000.;
                                ui.add(
                                    ProgressBar::new((frames as f32 / total as f32).min(0.99))
                                        .show_percentage(),
                                );
                            } else {
                                ui.spinner();
                            }
                        });
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                }
                result => {
                    match result.unwrap_or_else(|_| Err(anyhow::anyhow!("Render stopped"))) {
                        Ok(Output::Edit(p, msg)) => {
                            if *original == self.project
                                && original
                                    .tracks
                                    .iter()
                                    .zip(&self.project.tracks)
                                    .all(|(a, b)| a.same_identity(b))
                            {
                                self.project = *p;
                                self.status = msg;
                            } else {
                                self.status = "Project changed during render. Please retry.".into();
                            }
                        }
                        Ok(Output::Spectrum(id, s, l)) => {
                            if let Some(id) = id {
                                if self
                                    .floating
                                    .effects
                                    .track(&self.project)
                                    .is_some_and(|i| self.project.tracks[i].channel_id() == id)
                                {
                                    panel.spectrum = Some(s);
                                }
                            } else {
                                panel.master_spectrum = Some(s);
                            }
                            if l.is_some() {
                                panel.levels = l;
                            }
                        }
                        Err(e) => self.status = e.to_string(),
                    }
                    panel.job = None;
                }
            }
        }
        self.effects_window(ctx);
        self.instrument_window(ctx);
    }
}

#[test]
fn narrow_channel_editors_render_on_their_own_track() {
    use eframe::App;
    for scale in [1., 1.25] {
        let ctx = Context::default();
        let mut app = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        let id = app.project.tracks[1].channel_id();
        app.inserts.panel.effects = Some(Some(id));
        app.project.tracks[1].fx = super::effects::preset("Vocal");
        app.project.tracks.swap(0, 1);
        for caption in ["Refresh spectrum", "Add files"] {
            let before = app.project.clone();
            let mut visible = false;
            for _ in 0..3 {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 620.))),
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let output = ctx.run(raw, |ctx| app.update(ctx, &mut frame));
                if output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()==caption))
                {
                    visible = true;
                    break;
                }
            }
            assert!(visible, "missing {caption}");
            assert!(app.project == before);
            app.inserts.panel.effects = None;
            app.inserts.panel.instrument = Some(id);
        }
    }
}
