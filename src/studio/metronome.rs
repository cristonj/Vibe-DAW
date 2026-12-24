//! The metronome's switch, volume and when it plays.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Metronome {
    pub on: bool,
    /// Also how loud a count-in is.
    pub level: f32,
    pub recording_only: bool,
}
impl Default for Metronome {
    fn default() -> Self {
        Self {
            on: false,
            level: 0.7,
            recording_only: false,
        }
    }
}
impl Metronome {
    /// Whether it plays now. A count-in always does.
    fn clicks(self, recording: bool) -> bool {
        self.on && (recording || !self.recording_only)
    }
}

/// A pyramid with its pendulum leaning right.
fn glyph(p: &Painter, at: Pos2, ink: Color32) {
    let stroke = Stroke::new(2_f32, ink);
    let body = [
        at + vec2(-2.6, -7.5),
        at + vec2(2.6, -7.5),
        at + vec2(6.2, 7.),
        at + vec2(-6.2, 7.),
    ];
    p.add(Shape::closed_line(body.to_vec(), stroke));
    line_in(p, at + vec2(-5.2, 3.2), at + vec2(5.2, 3.2), stroke);
    line_in(p, at + vec2(0., 3.2), at + vec2(6.8, -5.6), stroke);
}
fn line_in(p: &Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    p.line_segment([a, b], stroke);
}

impl Studio {
    /// Sets what only the speakers get: how loud clicks are, and silence.
    pub(super) fn tell_speakers(&self) {
        let Some(player) = &self.player else { return };
        player.mute(self.speakers.muted);
        let m = self.metronome;
        // A sound previewed in the browser is not the song.
        let alone = self.library.previewing() && !self.playing;
        let song = if m.clicks(self.recording.running()) && !alone {
            m.level
        } else {
            0.
        };
        player.click(song, m.level);
    }
    pub(super) fn metronome_key(&mut self, ui: &mut Ui, key: Rect) {
        let hit = ui
            .interact(key, ui.id().with("metronome"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let on = self.metronome.on;
        let face = toolbar::cap(ui.painter(), key, &hit, on);
        glyph(ui.painter(), face.center(), FG);
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, "Metronome")
        });
        context_menu(&hit, |ui| {
            ui.set_width(210.);
            self.metronome_options(ui);
        });
        let tip = shortcuts::Command::Metronome.tip("Metronome", &self.producer);
        if hit
            .on_hover_text(format!("{tip}\nRight-click for its volume"))
            .clicked()
        {
            self.metronome.on = !on;
            toggle_sound(ui.ctx(), !on);
        }
    }
    pub(super) fn metronome_options(&mut self, ui: &mut Ui) {
        let m = &mut self.metronome;
        ui.horizontal(|ui| {
            ui.label("Volume");
            ui.spacing_mut().slider_width = 96.;
            let mut level = m.level * 100.;
            let slider = egui::Slider::new(&mut level, 5.0..=100.).show_value(false);
            if ui.add(slider).changed() {
                m.level = level / 100.;
            }
            ui.label(format!("{level:.0}%"));
        });
        ui.add(switch(&mut m.recording_only, "Only while recording", MINT));
    }
}

#[test]
fn the_metronome_can_wait_for_a_recording() {
    let mut m = Metronome::default();
    assert!(!m.clicks(true) && !m.clicks(false));
    m.on = true;
    assert!(m.clicks(true) && m.clicks(false));
    m.recording_only = true;
    assert!(m.clicks(true) && !m.clicks(false));
}
