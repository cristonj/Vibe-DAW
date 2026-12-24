use super::*;
use crate::{
    audio,
    dsp::analysis,
    edit,
    editor::audio::{
        trial,
        work::{self, Reads},
    },
    model::*,
};
#[derive(Default)]
pub(crate) struct Panel {
    pub(crate) instrument: Option<u64>,
    pub(crate) zone: usize,
    pub(crate) source: usize,
    pub(crate) effects: Option<Option<u64>>,
    pub(super) clipboard: Option<ChannelFx>,
    pub(super) compare: std::collections::HashMap<Option<u64>, compare::Compare>,
    pub(crate) levels: Option<Loudness>,
    pub(super) target: bool,
}
/// A measured song and what it measured.
pub(crate) struct Loudness {
    pub text: String,
    pub lufs: Option<f32>,
    pub song: Project,
}
fn render_channel(s: &Studio, id: u64, freeze: bool) {
    let Some(i) = s.project.tracks.iter().position(|t| t.channel_id() == id) else {
        return;
    };
    let (label, reads) = if freeze {
        ("Freezing track", Reads::Dry(id))
    } else {
        ("Bouncing audio", Reads::Mix(vec![id], None))
    };
    let again = work::again(move |s| render_channel(s, id, freeze));
    work::start(s, label, reads, again, move |p, progress| {
        let total = p.clock().seconds(p.beats().into()) * f64::from(audio::EXPORT_RATE);
        let stop = progress.part(0., 0.95).frames(total);
        if freeze {
            let frames = audio::render_track(p, i, &stop)?;
            edit::freeze(p, i, frames)
        } else {
            let frames = audio::render_range(p, 0., p.beats(), Some(&[i]), false, &stop)?;
            let name = format!("{} bounce", p.tracks[i].name);
            edit::bounce(p, &[i], &name, 0., frames)
        }
    });
}
impl Studio {
    pub(super) fn render_channel(&mut self, i: usize, freeze: bool) {
        render_channel(self, self.project.tracks[i].channel_id(), freeze);
    }
    pub(super) fn show_effects(&mut self, i: Option<usize>) {
        self.inserts.panel.effects = Some(i.map(|i| self.project.tracks[i].channel_id()));
    }
    pub(super) fn measure(&mut self) {
        self.inserts.panel.effects = Some(None);
        work::measure(self, |p, progress| {
            let total = p.clock().seconds(p.beats().into()) * f64::from(audio::EXPORT_RATE);
            let stop = progress.part(0., 0.9).frames(total);
            let frames = audio::render_range(&p, 0., p.beats(), None, true, &stop)?;
            let l = analysis::levels(&frames, audio::EXPORT_RATE);
            let fmt = |v: Option<f32>| v.map_or_else(|| "silent".into(), units::tenths);
            Ok(Loudness {
                text: format!("{} LUFS    {} dBTP", fmt(l.lufs), fmt(l.true_peak_dbfs)),
                lufs: l.lufs,
                song: p,
            })
        });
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
        if self.capture_target("tone") {
            let t = &mut self.project.tracks[0];
            t.tone = Tone::presets(t.sound).nth(2).map(|p| p.1);
            self.inserts.panel.instrument = Some(t.channel_id());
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
                self.heard.example(0, &frames);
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
        work::poll(ctx, self);
        trial::show(ctx, self);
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
        for caption in ["Press Play to see the spectrum", "Add files"] {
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

#[test]
fn opening_effects_renders_nothing() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
    s.show_effects(Some(0));
    s.show_effects(None);
    assert!(!s.edits.borrow().busy());
}
