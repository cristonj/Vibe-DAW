use super::*;
use crate::{
    dsp::{analysis, repair, separate, tune},
    files::Sample,
};
use anyhow::{Context as _, Result, ensure};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    mpsc,
};

/// Progress from here on is the first download of the speech model.
const FETCHING: usize = 1000;
type Output = Result<(Project, String)>;
#[derive(Clone)]
struct Job {
    before: Arc<Project>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    rx: Arc<Mutex<mpsc::Receiver<Output>>>,
}
fn key() -> Id {
    Id::new("audio-work")
}
pub(crate) fn start(
    ctx: &Context,
    s: &Studio,
    work: impl FnOnce(&mut Project, &dyn Fn() -> bool, &AtomicUsize) -> Result<String> + Send + 'static,
) {
    if ctx.data(|d| d.get_temp::<Job>(key()).is_some()) {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicUsize::new(0));
    let before = Arc::new(s.project.clone());
    let mut p = (*before).clone();
    ctx.data_mut(|d| {
        d.insert_temp(
            key(),
            Job {
                before,
                cancel: cancel.clone(),
                progress: progress.clone(),
                rx: Arc::new(Mutex::new(rx)),
            },
        )
    });
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let stopped = || cancel.load(Relaxed);
        let result = work(&mut p, &stopped, &progress).and_then(|label| {
            ensure!(!stopped(), "Cancelled");
            p.validate()?;
            Ok((p, label))
        });
        let _ = tx.send(result);
        ctx.request_repaint();
    });
}
pub(crate) fn poll(ui: &mut Ui, s: &mut Studio) {
    let Some(job) = ui.ctx().data(|d| d.get_temp::<Job>(key())) else {
        return;
    };
    let result = job.rx.lock().unwrap().try_recv();
    match result {
        Err(mpsc::TryRecvError::Empty) => {
            Window::new("Processing audio")
                .resizable(false)
                .collapsible(false)
                .show(ui.ctx(), |ui| {
                    let mut done = job.progress.load(Relaxed);
                    if done >= FETCHING {
                        done -= FETCHING;
                        ui.label(format!(
                            "Downloading the speech model · {}, once",
                            crate::speech::DOWNLOAD
                        ));
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            ProgressBar::new(done as f32 / 100.)
                                .desired_width(140.)
                                .animate(true),
                        );
                        if ui.ink_button("Cancel").clicked() {
                            job.cancel.store(true, Relaxed);
                            s.status = "Cancelled audio edit".into();
                            ui.ctx().data_mut(|d| d.remove::<Job>(key()));
                        }
                    });
                });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }
        Ok(Ok((p, label))) if *job.before == s.project => {
            s.project = p;
            s.status = label;
            s.repair_selection();
        }
        Ok(Ok(_)) => s.status = "Song changed during processing. Run the edit again.".into(),
        Ok(Err(e)) => s.status = e.to_string(),
        Err(_) => s.status = "Audio worker stopped".into(),
    }
    ui.ctx().data_mut(|d| d.remove::<Job>(key()));
}
/// The song with only these clips, and the beats they span.
fn excerpt(p: &Project, ids: &[edit::ClipId]) -> (Project, f32, f32) {
    let mut mix = p.clone();
    let (mut a, mut b) = (MAX_BEATS, 0_f32);
    for &(i, j) in ids {
        let c = &p.tracks[i].clips[j];
        a = a.min(c.start);
        b = b.max(c.end());
    }
    for (i, t) in mix.tracks.iter_mut().enumerate() {
        let mut j = 0;
        t.clips.retain(|_| {
            j += 1;
            ids.contains(&(i, j - 1))
        });
    }
    (mix, a, b)
}
pub(crate) fn render(ctx: &Context, s: &Studio, ids: Vec<edit::ClipId>, bounce: bool) {
    start(ctx, s, move |p, cancel, progress| {
        if !bounce {
            // One render per track keeps every part on a channel of its own.
            let mut by_track = std::collections::BTreeMap::<usize, Vec<edit::ClipId>>::new();
            for &id in &ids {
                by_track.entry(id.0).or_default().push(id);
            }
            let count = by_track.len();
            let mut done = String::new();
            for (n, (i, ids)) in by_track.into_iter().enumerate() {
                progress.store(5 + 90 * n / count, Relaxed);
                let (mix, a, b) = excerpt(p, &ids);
                let frames = crate::audio::render_range(&mix, a, b, Some(&[i]), false, cancel)?;
                done = edit::consolidate(p, &ids, frames)?;
            }
            return Ok(if count == 1 {
                done
            } else {
                format!("Consolidated clips on {count} tracks")
            });
        }
        let mut tracks: Vec<_> = ids.iter().map(|id| id.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let (mix, a, b) = excerpt(p, &ids);
        progress.store(20, Relaxed);
        let frames = crate::audio::render_range(&mix, a, b, Some(&tracks), false, cancel)?;
        progress.store(85, Relaxed);
        edit::bounce(p, &tracks, "Bounce", a, frames)
    });
}
pub(crate) fn export(ctx: &Context, s: &Studio, a: f32, b: f32) {
    if ctx.data(|d| d.get_temp::<Job>(key()).is_some()) {
        return;
    }
    let dialog = picker::Dialog::save("Selection.wav").filter("WAV", &["wav"]);
    let answer = picker::paths(ctx, dialog);
    start(ctx, s, move |p, cancel, progress| {
        let path = picker::chosen(&answer)
            .into_iter()
            .next()
            .context("Export cancelled")?;
        progress.store(15, Relaxed);
        let frames = crate::audio::render_range(p, a, b, None, true, cancel)?;
        progress.store(80, Relaxed);
        let sample = Sample::from_frames(frames, 48000)?;
        ensure!(!cancel(), "Cancelled");
        crate::files::atomic(&path, |file| {
            use std::io::Write;
            file.write_all(&sample.source)?;
            Ok(())
        })?;
        Ok(format!("Exported {}", path.display()))
    });
}
/// Writes what is sung in these clips as timed lyrics.
pub(crate) fn lyrics(ctx: &Context, s: &Studio, ids: Vec<edit::ClipId>) {
    start(ctx, s, move |p, cancel, progress| {
        let mut tracks: Vec<_> = ids.iter().map(|id| id.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let (mut mix, a, b) = excerpt(p, &ids);
        // Words are clearest without effects or a fader pulled down.
        for &i in &tracks {
            let t = &mut mix.tracks[i];
            let mut dry = Track::new(&t.name, t.sound);
            dry.id = t.id;
            dry.clips = std::mem::take(&mut t.clips);
            for c in &mut dry.clips {
                c.muted = false;
            }
            *t = dry;
        }
        let frames = crate::audio::render_range(&mix, a, b, Some(&tracks), false, cancel)?;
        let words = crate::speech::words(&frames, 48000, cancel, &|stage| {
            use crate::speech::Stage::*;
            progress.store(
                match stage {
                    Downloading(x) => FETCHING + (x * 100.) as usize,
                    Listening(x) => 5 + (x * 90.) as usize,
                },
                Relaxed,
            );
        })?;
        edit::lyrics::heard(p, &words, f64::from(a))
    });
}
pub(super) enum Tool {
    Noise,
    Clicks,
    Clip,
    Hum,
    Ess,
    Breath,
    Tune(tune::Tuning),
    Stems,
    Align(usize),
    Detect,
    Peak,
    Lufs,
    Strip,
    Quantize(f32, f32),
}
pub(super) fn run(ctx: &Context, s: &Studio, ids: Vec<edit::ClipId>, tool: Tool) {
    start(ctx, s, move |p, cancel, progress| {
        use Tool::*;
        match tool {
            Peak | Lufs => {
                return edit::normalize(
                    p,
                    &ids,
                    if matches!(tool, Peak) { -1. } else { -14. },
                    matches!(tool, Lufs),
                );
            }
            Strip => return edit::strip_silence(p, &ids, -45., 0.18, 0.025, 0.005),
            Quantize(grid, amount) => {
                return edit::quantize_audio(p, &ids, ids[0], grid, amount, p.swing);
            }
            _ => {}
        }
        let mut reports = vec![];
        for (n, &(i, j)) in ids.iter().enumerate() {
            ensure!(!cancel(), "Cancelled");
            progress.store(5 + 90 * n / ids.len(), Relaxed);
            let c = p.tracks[i].clips[j].clone();
            let sample = p.samples[c.sample.context("Select only audio clips")?].clone();
            let f = &sample.frames;
            let r = sample.rate;
            let frames = match &tool {
                Noise => {
                    repair::denoise(f, r, None, 0.7, cancel).context("Noise reduction stopped")?
                }
                Clicks => repair::declick(f, r, 0.7),
                Clip => repair::declip(f),
                Hum => repair::dehum(f, r, None),
                Ess => repair::deess(f, r, 0.65),
                Breath => repair::debreath(f, r, 12.),
                Tune(t) => tune::tune(f, r, t, cancel).context("Tuning stopped")?,
                Detect => {
                    let key = analysis::key(f, r).map_or_else(|| "Unclear key".into(), |x| x.0);
                    let bpm = analysis::tempo(f, r, None)
                        .map_or_else(|| "unclear tempo".into(), |x| format!("{:.1} BPM", x.bpm));
                    reports.push(format!("{} · {key} · {bpm}", c.name));
                    continue;
                }
                Stems => {
                    let parts = separate::stems(f, r, cancel).context("Separation stopped")?;
                    for (name, part) in [
                        ("Drums", parts.drums),
                        ("Bass", parts.bass),
                        ("Vocals", parts.vocals),
                        ("Other", parts.other),
                    ] {
                        ensure!(!cancel(), "Cancelled");
                        let mut t = Track::new(name, Sound::Audio);
                        let mut out = c.clone();
                        out.id = ObjectId::new();
                        out.link = None;
                        out.group = None;
                        out.name = name.into();
                        out.takes.clear();
                        out.sample = Some(p.samples.len());
                        p.samples.push(Sample::from_frames(part, r)?);
                        t.clips.push(out);
                        p.tracks.push(t);
                    }
                    edit::mute_clips(p, &[(i, j)], false, true)?;
                    continue;
                }
                Align(k) => {
                    let guide = &p.samples[*k];
                    ensure!(guide.rate == r, "Choose a guide with the same sample rate");
                    let map = analysis::align(f, &guide.frames, r, cancel);
                    ensure!(map.len() >= 2, "No matching attacks");
                    let map: Vec<_> = map
                        .into_iter()
                        .map(|(src, dst)| (dst as f64, src as f64))
                        .collect();
                    crate::dsp::stretch::render(
                        f,
                        r,
                        &map,
                        sample.seconds() as f64,
                        0.,
                        None,
                        StretchMode::Voice,
                        cancel,
                    )
                    .context("Alignment stopped")?
                }
                _ => unreachable!(),
            };
            ensure!(!cancel(), "Cancelled");
            progress.store(5 + (90 * n + 70) / ids.len(), Relaxed);
            let index = p.samples.len();
            p.samples.push(Sample::from_frames(frames, r)?);
            edit::replace_audio(p, &[(i, j)], index)?;
            edit::set_offset(p, &[(i, j)], false, c.offset)?;
            edit::set_loop_region(p, &[(i, j)], false, c.loop_region)?;
            edit::set_treatment(p, &[(i, j)], false, c.time)?;
        }
        Ok(if reports.is_empty() {
            format!("Processed {} recording(s)", ids.len())
        } else {
            reports.join(" · ")
        })
    });
}
