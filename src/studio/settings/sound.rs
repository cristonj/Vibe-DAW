//! Sound cards, microphones and instruments.
use super::*;
use crate::audio::devices::{self, Port, Ports};
use crate::model::{Clip, Track};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Found {
    ports: Arc<Mutex<Option<Ports>>>,
    asked: Option<Instant>,
}
impl Found {
    fn look(&mut self, ctx: &Context) {
        // Plugging something in should show up without closing the page.
        if self
            .asked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
        {
            ctx.request_repaint_after(Duration::from_secs(4));
            return;
        }
        self.asked = Some(Instant::now());
        let (ports, ctx) = (self.ports.clone(), ctx.clone());
        std::thread::spawn(move || {
            let found = Some(devices::ports());
            let mut ports = ports.lock().unwrap();
            if *ports != found {
                *ports = found;
                ctx.request_repaint();
            }
        });
    }
    fn example(&mut self) {
        let port = |name: &str, channels| Port {
            name: name.into(),
            rate: 48_000,
            channels,
            rates: vec![44_100, 48_000, 96_000],
        };
        *self.ports.lock().unwrap() = Some(Ports {
            outputs: vec![port("Headphones", 2), port("Studio interface", 4)],
            inputs: vec![port("Studio interface", 2)],
        });
    }
}
/// A dropdown of devices. The outer value is a new choice, the inner one a
/// device, or nothing to follow the system.
fn picker(ui: &mut Ui, ports: &[Port], chosen: Option<&str>) -> Option<Option<String>> {
    let system = ports.first().map_or("No device".into(), |p| {
        format!("System default · {}", p.name)
    });
    let name = chosen.map_or(system.clone(), str::to_owned);
    let mut picked = None;
    let width = ui.available_width().min(250.);
    let hit = ui.add(
        InkButton::new(&name)
            .min_size(vec2(width, 29.))
            .dropdown()
            .truncate(),
    );
    Popup::menu(&hit).width(300.).show(|ui| {
        if ui
            .add(InkButton::selectable(chosen.is_none(), system).truncate())
            .clicked()
        {
            picked = Some(None);
            ui.close();
        }
        for p in ports {
            let on = chosen == Some(p.name.as_str());
            if ui
                .add(InkButton::selectable(on, &p.name).truncate())
                .clicked()
            {
                picked = Some(Some(p.name.clone()));
                ui.close();
            }
        }
    });
    picked
}
fn describe(ports: &[Port], chosen: Option<&str>) -> String {
    let port = match chosen {
        Some(name) => match ports.iter().find(|p| p.name == name) {
            Some(p) => p,
            None => return "Not connected. The system default is used until it is.".into(),
        },
        None => match ports.first() {
            Some(p) => p,
            None => return "Nothing connected".into(),
        },
    };
    let rate = f64::from(port.rate) / 1000.;
    let channels = match port.channels {
        1 => "mono".into(),
        2 => "stereo".into(),
        n => format!("{n} channels"),
    };
    format!("{rate} kHz · {channels}")
}

impl Studio {
    /// Uses the saved sound devices from here on.
    pub(crate) fn apply_devices(&mut self) {
        let d = self.producer.devices().clone();
        devices::play_through(devices::Choice {
            name: d.output,
            rate: d.rate,
            buffer: d.buffer,
            pair: d.pair,
        });
        self.recording.prefer(d.input);
    }
    pub(super) fn sound_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.capture.is_some() || cfg!(test) {
            self.book.sound.example();
        } else {
            self.book.sound.look(&ctx);
        }
        let ports = self.book.sound.ports.lock().unwrap().clone();
        let looking = ports.is_none();
        let ports = ports.unwrap_or_default();
        let mut next = self.producer.devices().clone();
        let note = |list: &[Port], chosen: Option<&str>| {
            if looking {
                "Looking…".into()
            } else {
                describe(list, chosen)
            }
        };

        group(ui, "Sound");
        let chosen = next.output.clone();
        let text = note(&ports.outputs, chosen.as_deref());
        row(ui, "Play through", &text, |ui| {
            if let Some(new) = picker(ui, &ports.outputs, chosen.as_deref()) {
                next.output = new;
                // The rest belonged to the other device.
                (next.rate, next.buffer, next.pair) = (None, None, 0);
            }
        });
        let port = ports
            .outputs
            .iter()
            .find(|p| Some(&p.name) == next.output.as_ref())
            .or(ports.outputs.first());
        if let Some(port) = port {
            output_rows(ui, port, &mut next);
        }
        row(ui, "Test the sound", "Plays a chord through it.", |ui| {
            if ui
                .add_enabled(!self.playing, InkButton::new("Play"))
                .on_disabled_hover_text("Stop playback first.")
                .clicked()
                && !cfg!(test)
            {
                self.open_player();
                if let Some(player) = &self.player {
                    player.update(&chord(), 0., true);
                }
            }
        });

        group(ui, "Recording");
        let chosen = next.input.clone();
        let text = note(&ports.inputs, chosen.as_deref());
        row(ui, "Record from", &text, |ui| {
            if let Some(new) = picker(ui, &ports.inputs, chosen.as_deref()) {
                next.input = new;
            }
        });
        let mut prefs = self.producer.studio_prefs();
        let asks = "With your last choices. Off shows them first.";
        if flag(
            ui,
            "Record starts right away",
            asks,
            &mut prefs.record.direct,
        ) {
            self.producer.set_studio_prefs(prefs);
        }
        self.delay_row(ui, next.delay);
        let old = self.producer.devices().clone();
        if next != old {
            let sound = |d: &crate::panel::Devices| (d.output.clone(), d.rate, d.buffer, d.pair);
            let moved = sound(&next) != sound(&old);
            if moved || next.input != old.input {
                // It was measured with other devices.
                next.delay = None;
            }
            self.producer.set_devices(next);
            self.apply_devices();
            if moved {
                // Both streams open again on the new device when next needed.
                if self.playing {
                    self.stop();
                }
                self.player = None;
                self.plugged.rest();
            }
        }

        group(ui, "Keyboards and controllers");
        let mut none = true;
        for name in &self.plugged.names {
            none = false;
            let on = self.plugged.lit();
            row(
                ui,
                name,
                "Connected. Plays the selected instrument.",
                |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                    let ink = if on { FG } else { MINT };
                    ui.painter().circle_filled(r.center(), 4., ink);
                },
            );
        }
        for name in &self.plugged.busy {
            none = false;
            row(
                ui,
                name,
                "In use by another app. Close it to play here.",
                |ui| {
                    ui.label(RichText::new("Busy").color(AMBER));
                },
            );
        }
        if let Some(why) = self.plugged.refusal() {
            ui.colored_label(AMBER, why);
        } else if none {
            label(
                ui,
                "Plug in a MIDI keyboard, pad or controller. It connects by itself.",
            );
        }

        group(ui, "Control sounds");
        self.sound_options(ui);
    }

    fn delay_row(&mut self, ui: &mut Ui, delay: Option<crate::panel::Delay>) {
        let probe = self.delay_probe();
        let (busy, said) = (probe.busy(), probe.said.clone());
        let note = match (busy, said, delay) {
            (true, ..) => "Listening to four clicks…".into(),
            (_, Some(said), _) => said,
            (.., Some(_)) => "New takes line up with it.".into(),
            _ => "Listens for clicks, so takes line up exactly.".into(),
        };
        let mut measure = false;
        row(ui, "Round-trip delay", &note, |ui| {
            let name = if delay.is_some() { "Again" } else { "Measure" };
            measure = ui.add_enabled(!busy, InkButton::new(name)).clicked();
            if let Some(d) = delay {
                ui.label(format!("{:.1} ms", d.total));
            }
        });
        if measure {
            self.measure_delay();
        }
    }
}
/// How the chosen output plays.
fn output_rows(ui: &mut Ui, port: &Port, next: &mut crate::panel::Devices) {
    let khz = |rate: u32| format!("{} kHz", f64::from(rate) / 1000.);
    if port.rates.len() > 1 {
        row(ui, "Sample rate", "", |ui| {
            let mut all = vec![(None, format!("Automatic · {}", khz(port.rate)))];
            all.extend(port.rates.iter().map(|&r| (Some(r), khz(r))));
            if let Some(rate) = pick(ui, &all, next.rate) {
                next.rate = rate;
            }
        });
    }
    let rate = next.rate.unwrap_or(port.rate).max(1);
    let note = "Smaller reacts sooner. Larger survives a busy computer.";
    row(ui, "Buffer", note, |ui| {
        let mut all = vec![(None, "Automatic".to_owned())];
        all.extend(devices::BUFFERS.map(|n| {
            let ms = n as f32 * 1000. / rate as f32;
            (Some(n), format!("{n} · {ms:.1} ms"))
        }));
        if let Some(buffer) = pick(ui, &all, next.buffer) {
            next.buffer = buffer;
        }
    });
    if port.channels > 3 {
        row(ui, "Outputs", "Which pair carries the mix.", |ui| {
            let all: Vec<_> = (0..port.channels / 2)
                .map(|i| (i, format!("{} + {}", 2 * i + 1, 2 * i + 2)))
                .collect();
            if let Some(pair) = pick(ui, &all, next.pair) {
                next.pair = pair;
            }
        });
    }
}
/// A dropdown of named choices.
fn pick<T: Copy + PartialEq>(ui: &mut Ui, all: &[(T, String)], now: T) -> Option<T> {
    let name = all.iter().find(|a| a.0 == now).map_or("Custom", |a| &a.1);
    let mut picked = None;
    ui.ink_menu_button(name, |ui| {
        for (value, name) in all {
            if ui.add(InkButton::selectable(*value == now, name)).clicked() {
                picked = Some(*value);
                ui.close();
            }
        }
    });
    picked
}
fn chord() -> Project {
    let mut track = Track::new("Test", Sound::Keys);
    let mut clip = Clip::new("Test", 0., 4.);
    for pitch in [48, 60, 64, 67] {
        clip.add(pitch, 0., 2., 0.7);
    }
    track.clips.push(clip);
    Project {
        tracks: vec![track],
        ..Default::default()
    }
}
#[test]
fn a_missing_device_falls_back_and_says_so() {
    let ports = [Port {
        name: "Headphones".into(),
        rate: 44_100,
        channels: 2,
        rates: vec![],
    }];
    assert_eq!(describe(&ports, None), "44.1 kHz · stereo");
    assert!(describe(&ports, Some("Old interface")).starts_with("Not connected"));
    assert_eq!(describe(&[], None), "Nothing connected");
}
