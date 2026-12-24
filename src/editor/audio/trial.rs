//! Sets up an audio tool and lets the musician hear the clip before and after
//! it, looped, before the song changes.
use super::{
    jobs::{self, Tool},
    work::{self, find, uids},
    *,
};
use crate::{
    files::Sample,
    work::{Progress, Work},
};
use anyhow::Result;
use std::collections::HashSet;

/// Columns in the picture of the sound.
const COLUMNS: usize = 352;
const WIDTH: f32 = 380.;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Before,
    After,
    /// Only what the tool takes out, to hear whether it takes too much.
    Removed,
}
/// A finished try.
struct Ready {
    tool: Tool,
    song: Arc<Project>,
    /// Its clips, which can be more than went in.
    ids: HashSet<u64>,
    removed: Option<Arc<Project>>,
    message: String,
    /// The first clip, louder and softer over its length.
    before: Vec<f32>,
    after: Vec<f32>,
}
pub(crate) struct Trial {
    tool: Tool,
    clips: Vec<u64>,
    what: String,
    tab: u64,
    /// The song the tries are made from.
    song: Arc<Project>,
    ready: Option<Ready>,
    job: Option<(Tool, Work<Ready>)>,
    side: Side,
    trouble: Option<(Tool, String)>,
    /// Apply was pressed before the try was ready.
    applying: bool,
}
impl Trial {
    fn cancel(&mut self) {
        if let Some((_, job)) = self.job.take() {
            job.progress.cancel();
        }
    }
    fn ready(&self) -> Option<&Ready> {
        self.ready.as_ref().filter(|r| r.tool == self.tool)
    }
    /// The version to listen to, and its clips.
    fn version(&self) -> (HashSet<u64>, Option<Arc<Project>>) {
        let plain = || (self.clips.iter().copied().collect(), None);
        // While a new try is made, the last one still says more than nothing.
        let Some(r) = &self.ready else {
            return plain();
        };
        match self.side {
            Side::Before => plain(),
            Side::After => (r.ids.clone(), Some(r.song.clone())),
            Side::Removed => (r.ids.clone(), r.removed.clone()),
        }
    }
}
impl Drop for Trial {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn last_used(tool: &Tool) -> Id {
    Id::new(("audio tool", tool.title()))
}
/// Opens the panel with the settings this tool was last used with.
pub(super) fn open(s: &mut Studio, ctx: &Context, ids: &[edit::ClipId], tool: Tool) {
    let Some(&(i, j)) = ids.first() else { return };
    let tool = ctx.data(|d| d.get_temp(last_used(&tool))).unwrap_or(tool);
    let what = if ids.len() == 1 {
        s.project.tracks[i].clips[j].name.clone()
    } else {
        format!("{} clips", ids.len())
    };
    s.trial = Some(Trial {
        tool,
        clips: uids(s, ids),
        what,
        tab: s.tab(),
        song: Arc::new(s.project.clone()),
        ready: None,
        job: None,
        side: Side::After,
        trouble: None,
        applying: false,
    });
}

fn attempt(before: &Project, clips: &[u64], tool: &Tool, progress: &Progress) -> Result<Ready> {
    let mut song = before.clone();
    let ids = places(&song, clips);
    let message = jobs::process(&mut song, &ids, tool, progress)?;
    progress.check()?;
    song.validate()?;
    let old: HashSet<u64> = clip_ids(before).collect();
    let ids: HashSet<u64> = clip_ids(&song)
        .filter(|id| clips.contains(id) || !old.contains(id))
        .collect();
    let removed = if tool.removes() {
        Some(Arc::new(difference(before, &song, clips)?))
    } else {
        None
    };
    let same: HashSet<u64> = clips.iter().copied().collect();
    let (i, j) = places(before, clips)[0];
    let c = &before.tracks[i].clips[j];
    let look = |p: &Project, ids| shape(&p.tracks[i], p, ids, c.start, c.end());
    let (before, after) = (look(before, &same), look(&song, &ids));
    // Landing compares recordings by hash. Take that time here.
    for sample in &song.samples {
        sample.source_hash();
    }
    Ok(Ready {
        tool: tool.clone(),
        before,
        after,
        song: Arc::new(song),
        ids,
        removed,
        message,
    })
}
fn clip_ids(p: &Project) -> impl Iterator<Item = u64> {
    p.tracks.iter().flat_map(|t| &t.clips).map(|c| c.id.0)
}
fn places(p: &Project, uids: &[u64]) -> Vec<edit::ClipId> {
    let place = |id: &u64| {
        p.tracks.iter().enumerate().find_map(|(i, t)| {
            let j = t.clips.iter().position(|c| c.id.0 == *id)?;
            Some((i, j))
        })
    };
    uids.iter().filter_map(place).collect()
}
/// The song with only what the tool took out of these clips.
fn difference(before: &Project, after: &Project, clips: &[u64]) -> Result<Project> {
    let mut song = after.clone();
    let pairs = places(before, clips).into_iter().zip(places(after, clips));
    for ((a, b), (i, j)) in pairs {
        let (Some(old), Some(new)) = (
            before.tracks[a].clips[b].sample,
            after.tracks[i].clips[j].sample,
        ) else {
            continue;
        };
        let (old, new) = (&before.samples[old], &after.samples[new]);
        let frames = (old.frames.iter().zip(new.frames.iter()))
            .map(|(x, y)| [x[0] - y[0], x[1] - y[1]])
            .collect();
        song.tracks[i].clips[j].sample = Some(song.samples.len());
        song.samples.push(Sample::from_frames(frames, old.rate)?);
    }
    Ok(song)
}
/// The peaks of these clips between two beats.
fn shape(t: &Track, p: &Project, ids: &HashSet<u64>, a: f32, b: f32) -> Vec<f32> {
    let k = p.clock();
    let beat = |i: usize| a + (b - a) * i as f32 / COLUMNS as f32;
    let peak = |c: &Clip, from: f32, to: f32| {
        let Some(s) = c.sample.and_then(|i| p.samples.get(i)) else {
            return 0.;
        };
        let len = s.frames.len();
        let frame = |b: f32| (edit::clips::source(&k, c, b).max(0.) * s.rate as f32) as usize;
        let (mut from, mut to) = (frame(from), frame(to));
        if c.repeat && len > 0 {
            (from, to) = (from % len, from % len + (to - from.min(to)));
        }
        let (from, to) = (from.min(len), to.min(len));
        let span = if c.reverse {
            len - to..len - from
        } else {
            from..to
        };
        let top = (s.frames[span].iter().flatten()).fold(0_f32, |top, v| top.max(v.abs()));
        top * crate::audio::db(c.gain_db)
    };
    (0..COLUMNS)
        .map(|i| {
            let (from, to) = (beat(i), beat(i + 1));
            (t.clips.iter())
                .filter(|c| ids.contains(&c.id.0) && c.start < to && c.end() > from)
                .map(|c| peak(c, from.max(c.start), to.min(c.end())))
                .fold(0., f32::max)
        })
        .collect()
}

pub(crate) fn show(ctx: &Context, s: &mut Studio) {
    let Some(mut t) = s.trial.take() else {
        return;
    };
    if t.tab != s.tab() {
        // It waits for its own song, unless that was closed.
        if s.has_tab(t.tab) {
            s.trial = Some(t);
        }
        return;
    }
    if find(s, &t.clips).len() != t.clips.len() {
        quiet(s);
        return;
    }
    let reads = || jobs::reads(&t.tool, t.clips.clone());
    if !reads().same(&t.song, &s.project) {
        t.song = Arc::new(s.project.clone());
        t.ready = None;
        t.trouble = None;
        t.cancel();
    }
    poll(ctx, &mut t, s);
    if t.applying && t.ready().is_some() {
        apply(ctx, t, s);
        return;
    }
    t.applying &= t.trouble.is_none();
    let mut open = true;
    let mut done = false;
    crate::studio::studio_window(ctx, t.tool.title(), &mut open, WIDTH, |ui| {
        done = panel(ui, &mut t, s);
    });
    if done {
        t.applying = true;
        ctx.request_repaint();
    }
    if open {
        s.trial = Some(t);
    } else {
        quiet(s);
    }
}
/// Stops the loop of a panel that closes.
fn quiet(s: &mut Studio) {
    if s.section.as_ref().is_some_and(|s| s.trial) {
        s.stop();
    }
}
fn apply(ctx: &Context, mut t: Trial, s: &mut Studio) {
    let Some(r) = t.ready.take() else { return };
    quiet(s);
    ctx.data_mut(|d| d.insert_temp(last_used(&t.tool), t.tool.clone()));
    let reads = jobs::reads(&t.tool, t.clips.clone());
    let (clips, tool) = (t.clips.clone(), t.tool.clone());
    let again = work::again(move |s| jobs::run(s, find(s, &clips), tool.clone()));
    let song = Box::new((*r.song).clone());
    work::land(
        s,
        t.tool.title(),
        reads,
        again,
        t.song.clone(),
        song,
        r.message,
    );
}
fn poll(ctx: &Context, t: &mut Trial, s: &mut Studio) {
    if let Some((tool, job)) = &t.job {
        while s.capturing() && job.progress.get() < 1. {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Some(result) = job.poll() {
            match result {
                Ok(ready) => {
                    t.ready = Some(ready);
                    t.trouble = None;
                }
                Err(e) => t.trouble = Some((tool.clone(), format!("{e:#}"))),
            }
            t.job = None;
            listen(t, s, false);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
    let known = t.ready().is_some()
        || t.job.as_ref().is_some_and(|(tool, _)| *tool == t.tool)
        || t.trouble.as_ref().is_some_and(|(tool, _)| *tool == t.tool);
    // A slider being dragged is not settled yet.
    if !known && !ctx.input(|i| i.pointer.any_down()) {
        t.cancel();
        let (song, clips, tool) = (t.song.clone(), t.clips.clone(), t.tool.clone());
        let wake = ctx.clone();
        let work = Work::spawn(t.tool.title(), move |progress| {
            let ready = attempt(&song, &clips, &tool, progress);
            wake.request_repaint();
            ready
        });
        t.job = Some((t.tool.clone(), work));
    }
}
/// Starts the loop, or changes what is in it while it plays.
fn listen(t: &Trial, s: &mut Studio, start: bool) {
    if start || s.section.as_ref().is_some_and(|s| s.trial) {
        let (ids, song) = t.version();
        s.listen_version(ids, song);
    }
}

/// Returns true when the change should be made.
fn panel(ui: &mut Ui, t: &mut Trial, s: &mut Studio) -> bool {
    ui.spacing_mut().item_spacing = vec2(8., 7.);
    ui.add(Label::new(RichText::new(&t.what).color(DIM)).truncate());
    settings(ui, &mut t.tool, &s.project);
    ui.add_space(2.);
    picture(ui, t, s);
    let playing = s.section.as_ref().is_some_and(|s| s.trial);
    ui.horizontal(|ui| {
        let (glyph, hint) = if playing {
            (Icon::Stop, "Stop")
        } else {
            (Icon::Loop, "Loop the clip on its own")
        };
        let ink = if playing { FG } else { MINT };
        if control(ui, glyph, "", hint, RAISED, ink).clicked() {
            if playing {
                quiet(s);
            } else {
                listen(t, s, true);
            }
        }
        let mut sides = vec![(Side::Before, "Before"), (Side::After, "After")];
        if t.tool.removes() {
            sides.push((Side::Removed, "Removed"));
        } else if t.side == Side::Removed {
            t.side = Side::After;
        }
        if segments(ui, &mut t.side, &sides) {
            listen(t, s, false);
        }
        if let Some((_, job)) = &t.job {
            ui.add(Spinner::new().size(14.));
            label(ui, &format!("{}%", job.progress.percent()));
        }
    });
    let trouble = t.trouble.as_ref().map(|t| t.1.clone());
    if let Some(text) = trouble.or_else(|| t.ready().and_then(warning)) {
        ui.label(RichText::new(text).color(AMBER));
    } else if t.side == Side::Removed {
        label(ui, "Hear a voice or notes in here? Turn the strength down.");
    }
    ui.add_space(2.);
    let mut done = false;
    ui.horizontal(|ui| {
        let able = !t.applying && t.trouble.is_none();
        ui.add_enabled_ui(able, |ui| {
            let name = if t.applying { "Applying…" } else { "Apply" };
            done = primary(ui, name).clicked();
        });
        let usual = t.tool.usual();
        if usual != t.tool && ui.ink_button("Reset").clicked() {
            t.tool = usual;
        }
    });
    done
}
/// What to know before a louder clip goes into the mix.
fn warning(r: &Ready) -> Option<String> {
    let top = r.after.iter().copied().fold(0., f32::max);
    let over = 20. * top.max(1e-6).log10();
    (matches!(r.tool, Tool::Lufs(_)) && over > 0.05).then(|| {
        format!("Peaks reach {over:.1} dB over full scale. Choose a quieter target or add a limiter to the track.")
    })
}
fn settings(ui: &mut Ui, tool: &mut Tool, p: &Project) {
    match tool {
        Tool::Noise(x) | Tool::Clicks(x) | Tool::Ess(x) => strength(ui, x, 0.7),
        Tool::Clip => label(
            ui,
            "Rounds off the flat tops of a recording that was too loud.",
        ),
        Tool::Hum(hz) => {
            row(ui, "Mains hum", |ui| {
                let choices = [(None, "Find it"), (Some(50), "50 Hz"), (Some(60), "60 Hz")];
                segments(ui, hz, &choices);
            });
            label(ui, "50 Hz in most of the world, 60 Hz in the Americas.");
        }
        Tool::Breath(db) => slide(ui, "Quieter by", db, 0.0..=30., 12., 1., " dB"),
        Tool::Tune(t) => tuning(ui, t, p),
        Tool::Peak(_) | Tool::Lufs(_) => loudness(ui, tool),
        Tool::Strip(db, gap) => {
            slide(ui, "Quieter than", db, -70.0..=-20., -45., 1., " dB");
            slide(ui, "Longer than", gap, 0.05..=2., 0.18, 1., " s");
        }
        Tool::Quantize(grid, amount) => {
            row(ui, "Grid", |ui| {
                let grids = [(1., "1/4"), (0.5, "1/8"), (0.25, "1/16"), (0.125, "1/32")];
                segments(ui, grid, &grids);
            });
            strength(ui, amount, 1.);
        }
        Tool::Stems | Tool::Align(_) | Tool::Detect => {}
    }
}
fn loudness(ui: &mut Ui, tool: &mut Tool) {
    let mut lufs = matches!(tool, Tool::Lufs(_));
    row(ui, "Measure", |ui| {
        if segments(ui, &mut lufs, &[(true, "Loudness"), (false, "Peak")]) {
            *tool = if lufs {
                Tool::Lufs(-14.)
            } else {
                Tool::Peak(-1.)
            };
        }
    });
    match tool {
        Tool::Lufs(target) => {
            slide(ui, "Target", target, -36.0..=-6., -14., 1., " LUFS");
            row(ui, "", |ui| {
                for (name, value, hint) in [
                    (
                        "Streaming",
                        -14.,
                        "-14 LUFS, as Spotify and YouTube play it",
                    ),
                    ("Podcast", -16., "-16 LUFS, as Apple Podcasts asks for"),
                    ("Broadcast", -23., "-23 LUFS, the European broadcast level"),
                ] {
                    let hit = ui.add(InkButton::selectable(*target == value, name));
                    if hit.on_hover_text(hint).clicked() {
                        *target = value;
                    }
                }
            });
        }
        Tool::Peak(target) => slide(ui, "Target", target, -24.0..=0., -1., 1., " dB"),
        _ => {}
    }
}
fn tuning(ui: &mut Ui, t: &mut Tuning, p: &Project) {
    row(ui, "Style", |ui| {
        for (name, set, hint) in [
            ("Natural", (0.68, 70., 1.), "Close to how it was sung"),
            ("Hard", (1., 0., 0.), "Every note snaps into place"),
        ] {
            let on = (t.strength, t.glide_ms, t.vibrato) == set;
            if ui.ink_selectable(on, name).on_hover_text(hint).clicked() {
                (t.strength, t.glide_ms, t.vibrato) = set;
            }
        }
    });
    strength(ui, &mut t.strength, 0.68);
    slide(ui, "Glide", &mut t.glide_ms, 0.0..=500., 70., 1., " ms");
    slide(ui, "Vibrato", &mut t.vibrato, 0.0..=1., 1., 100., "%");
    row(ui, "Notes", |ui| {
        let all = t.classes == [true; 12];
        if ui.ink_selectable(all, "Every note").clicked() {
            t.classes = [true; 12]
        }
        if let Some(scale) = crate::editor::tools::scale(&p.key)
            && ui.ink_selectable(t.classes == scale, &p.key).clicked()
        {
            t.classes = scale
        }
    });
    let names = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 3.;
        let width = (ui.available_width() - 33.) / 12.;
        for (on, name) in t.classes.iter_mut().zip(names) {
            let key = InkButton::selectable(*on, name).min_size(vec2(width, 26.));
            if ui.add(key.frame_when_inactive(true)).clicked() {
                *on = !*on
            }
        }
    });
    // Without a note there is nothing to tune to.
    if t.classes == [false; 12] {
        t.classes = [true; 12];
    }
}
fn strength(ui: &mut Ui, x: &mut f32, usual: f32) {
    slide(ui, "Strength", x, 0.0..=1., usual, 100., "%");
}
fn row(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(84., 28.), Sense::hover());
        let at = r.left_center();
        text(ui.painter(), at, Align2::LEFT_CENTER, name, 13., DIM);
        ui.spacing_mut().item_spacing.x = 4.;
        add(ui)
    });
}
/// A slider and the number it stands for, which can be typed. `by` turns the
/// value into that number.
fn slide(
    ui: &mut Ui,
    name: &str,
    x: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    usual: f32,
    by: f32,
    unit: &str,
) {
    row(ui, name, |ui| {
        let (low, high) = (*range.start(), *range.end());
        let part = |v: f32| (v - low) / (high - low);
        let wide = ui.available_width() - 90.;
        let (r, hit) = ui.allocate_exact_size(vec2(wide, 28.), Sense::click_and_drag());
        let lane = r.shrink2(vec2(9., 0.));
        value_menu(&hit, x, range.clone(), usual);
        let old = part(*x);
        let new = travel(&hit, old, lane.left(), lane.width(), false, part(usual));
        if new != old {
            // Settings sit on whole steps of what is shown.
            let step = if (high - low) * by > 10. { 1. } else { 0.01 };
            let value = (low + (high - low) * new) * by;
            *x = ((value / step).round() * step / by).clamp(low, high);
        }
        let lit = hit.hovered() || hit.dragged();
        slider_thumb(ui.painter(), lane, part(*x), MINT, lit, false);
        hit.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(*x * by), name));
        ui.spacing_mut().interact_size.x = 82.;
        let mut value = *x * by;
        let key = DragValue::new(&mut value).range(low * by..=high * by);
        if ui
            .add(number_key(key.max_decimals(2).suffix(unit)))
            .changed()
        {
            *x = value / by;
        }
    });
}
/// The sound before, dim, with the sound after on top.
fn picture(ui: &mut Ui, t: &Trial, s: &Studio) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6., BASE);
    let area = r.shrink2(vec2(8., 7.));
    let Some(ready) = &t.ready else {
        if t.trouble.is_none() {
            text(
                &p,
                r.center(),
                Align2::CENTER_CENTER,
                "Listening…",
                12.5,
                DIM,
            );
        }
        return;
    };
    let top = |v: &[f32]| v.iter().copied().fold(0., f32::max);
    let full = top(&ready.before).max(top(&ready.after)).max(0.05);
    let column = |x: std::ops::Range<f32>| {
        let at = |x: f32| (x / area.width() * COLUMNS as f32) as usize;
        let from = at(x.start).min(COLUMNS - 1);
        from..at(x.end).clamp(from + 1, COLUMNS)
    };
    let old = |x| top(&ready.before[column(x)]) / full;
    let new = |x| top(&ready.after[column(x)]) / full;
    let was = PINK.gamma_multiply(0.75);
    let fresh = if t.ready().is_some() {
        MINT
    } else {
        MINT.gamma_multiply(0.45)
    };
    // The quieter one is in front, so both show.
    match t.side {
        Side::Before => wave_paint::wave(&p, area, DIM, old),
        Side::After => {
            wave_paint::wave(&p, area, was, |x| old(x.clone()).max(new(x)));
            wave_paint::wave(&p, area, fresh, new);
        }
        Side::Removed => {
            wave_paint::wave(&p, area, was, |x| (old(x.clone()) - new(x)).max(0.));
        }
    }
    let Some(&(i, j)) = find(s, &t.clips).first() else {
        return;
    };
    let c = &s.project.tracks[i].clips[j];
    let at = (s.beat - c.start) / c.length;
    if s.section.as_ref().is_some_and(|s| s.trial) && (0.0..1.).contains(&at) {
        let x = area.left() + area.width() * at;
        p.vline(x, r.y_range(), Stroke::new(1.5_f32, PLAYHEAD));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of tone with noise, a click in the middle, then silence.
    fn studio() -> (Studio, Context) {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut t = Track::new("Vocals", Sound::Audio);
        let mut c = Clip::new("Take", 4., 4.);
        c.sample = Some(0);
        t.clips.push(c);
        let frames = (0..96_000).map(|n| {
            let tone = if n < 48_000 {
                (n as f32 * 0.05).sin() * 0.2
            } else {
                0.
            };
            [if n == 20_000 { 0.95 } else { tone }; 2]
        });
        s.project = Project {
            tracks: vec![t],
            samples: vec![Sample::from_frames(frames.collect(), 48_000).unwrap()],
            ..Default::default()
        };
        (s, ctx)
    }
    fn settle(s: &mut Studio, ctx: &Context) {
        for _ in 0..4000 {
            let _ = ctx.run(RawInput::default(), |ctx| show(ctx, s));
            let waits = |t: &Trial| t.job.is_some() || t.applying;
            if !s.trial.as_ref().is_some_and(waits) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the try never ended");
    }

    #[test]
    fn a_try_leaves_the_song_alone_until_it_is_applied() {
        let (mut s, ctx) = studio();
        let before = s.project.clone();
        open(&mut s, &ctx, &[(0, 0)], Tool::Clicks(0.7));
        settle(&mut s, &ctx);
        assert!(s.project == before);
        let t = s.trial.as_ref().unwrap();
        let r = t.ready().unwrap();
        let top = |v: &[f32]| v.iter().copied().fold(0., f32::max);
        assert!(top(&r.before) > 0.9 && top(&r.after) < 0.25);
        // What was removed is the click and nothing else.
        let removed = r.removed.as_ref().unwrap();
        let sound = &removed.samples[removed.tracks[0].clips[0].sample.unwrap()];
        let loud = sound.frames.iter().filter(|f| f[0].abs() > 0.01).count();
        assert!((1..60).contains(&loud), "{loud}");

        s.trial.as_mut().unwrap().applying = true;
        settle(&mut s, &ctx);
        assert!(s.trial.is_none() && s.project != before);
        let c = &s.project.tracks[0].clips[0];
        let sound = &s.project.samples[c.sample.unwrap()];
        assert!(sound.frames.iter().all(|f| f[0].abs() < 0.25));
    }
    #[test]
    fn a_new_setting_makes_a_new_try_and_is_remembered() {
        let (mut s, ctx) = studio();
        open(&mut s, &ctx, &[(0, 0)], Tool::Lufs(-14.));
        settle(&mut s, &ctx);
        s.trial.as_mut().unwrap().tool = Tool::Lufs(-20.);
        settle(&mut s, &ctx);
        let gain = |r: &Ready| r.song.tracks[0].clips[0].gain_db;
        let quiet = gain(s.trial.as_ref().unwrap().ready().unwrap());
        s.trial.as_mut().unwrap().applying = true;
        settle(&mut s, &ctx);
        assert_eq!(s.project.tracks[0].clips[0].gain_db, quiet);
        open(&mut s, &ctx, &[(0, 0)], Tool::Lufs(-14.));
        assert!(s.trial.as_ref().unwrap().tool == Tool::Lufs(-20.));
    }
    #[test]
    fn stripped_clips_are_all_heard_and_an_impossible_target_says_so() {
        let (mut s, ctx) = studio();
        open(&mut s, &ctx, &[(0, 0)], Tool::Strip(-45., 0.18));
        settle(&mut s, &ctx);
        let t = s.trial.as_ref().unwrap();
        let (ids, song) = t.version();
        let song = song.unwrap();
        assert!(!song.tracks[0].clips.is_empty());
        assert!(song.tracks[0].clips.iter().all(|c| ids.contains(&c.id.0)));
        assert!(song.tracks[0].clips.iter().map(|c| c.length).sum::<f32>() < 3.);

        s.project.samples[0] = Sample::from_frames(vec![[1e-4; 2]; 96_000], 48_000).unwrap();
        open(&mut s, &ctx, &[(0, 0)], Tool::Peak(-1.));
        settle(&mut s, &ctx);
        assert!(s.trial.as_ref().unwrap().trouble.is_some());
    }
}
