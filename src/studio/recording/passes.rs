use super::*;

#[derive(Default)]
pub(super) struct Plan {
    pub count: u32,
    pub from: u32,
    pub to: u32,
    pub punch: bool,
    pub looping: bool,
    pub target: Option<usize>,
    pub origin: f32,
}
impl Plan {
    pub fn setup(&mut self, ui: &mut Ui, p: &Project) {
        ui.horizontal(|ui| {
            ui.label("Count-in");
            for (n, label) in ["Off", "1 bar", "2 bars"].iter().enumerate() {
                if choice_key(ui, label, self.count == n as u32).clicked() {
                    self.count = n as u32;
                }
            }
            ui.separator();
            ui.add(switch(&mut self.punch, "Punch", MINT));
            if !self.punch {
                self.looping = false;
            }
            ui.add_enabled(self.punch, switch(&mut self.looping, "Loop", MINT));
        });
        if self.punch {
            ui.horizontal(|ui| {
                let last = p.meter.bar_at(MAX_BEATS).max(2);
                ui.label("From bar");
                ui.add(DragValue::new(&mut self.from).range(1..=last - 1));
                ui.label("Until bar");
                ui.add(DragValue::new(&mut self.to).range(self.from + 1..=last));
            });
        }
        ui.horizontal(|ui| {
            ui.label("Record into");
            let title = self
                .target
                .and_then(|i| p.tracks.get(i))
                .map_or("New audio track", |t| t.name.as_str());
            ui.ink_menu_button(title, |ui| {
                if ui.ink_button("New audio track").clicked() {
                    self.target = None;
                    ui.close();
                }
                for (i, t) in p.tracks.iter().enumerate().filter(|(_, t)| {
                    t.sound == Sound::Audio && !t.bus && !t.disabled && t.frozen.is_none()
                }) {
                    if ui
                        .ink_button(&t.name)
                        .on_hover_text("Record into this track")
                        .clicked()
                    {
                        self.target = Some(i);
                        ui.close();
                    }
                }
            });
        });
    }
    pub fn end(&self, p: &Project) -> f32 {
        p.meter.bar_start(self.to.max(1))
    }
    pub fn period(&self, p: &Project, start: f32) -> f64 {
        p.clock().span(start as f64, self.end(p) as f64)
    }
    pub fn backing(&self, p: &Project, start: f32, music: bool) -> (Project, f32, f64) {
        let mut song = p.clone();
        if !music {
            song.tracks.clear();
        }
        let sig = p.meter.signature_at(start);
        let lead = self.count as f32 * sig.length();
        let shift = (lead - start).max(0.);
        if shift > 0. {
            for track in &mut song.tracks {
                for clip in &mut track.clips {
                    clip.start += shift;
                }
            }
            for change in &mut song.tempo {
                change.beat += shift;
            }
        }
        let at = start + shift;
        let first = (at - lead).max(0.);
        if lead > 0. {
            let mut click = Track::new("Count-in", Sound::Drums);
            click.solo = song.tracks.iter().any(|t| t.solo);
            let mut clip = Clip::new("Count-in", first, lead);
            for i in 0..self.count * sig.numerator as u32 {
                clip.add(
                    if i.is_multiple_of(sig.numerator as u32) {
                        37
                    } else {
                        42
                    },
                    i as f32 * sig.unit(),
                    0.07,
                    0.85,
                );
            }
            click.clips.push(clip);
            song.tracks.push(click);
        }
        song.repeat = self.looping;
        if self.looping {
            song.loop_start = at;
            song.loop_end = self.end(p) + shift;
        }
        let delay = song.clock().span(first as f64, at as f64);
        (song, first, delay)
    }
    pub fn assign(&self, p: &Project, c: &mut Clip, seconds: f32) {
        if !self.looping {
            return;
        }
        let period = self.period(p, c.start);
        let count = ((seconds as f64 / period + 0.00001).floor() as usize).min(64);
        if count == 0 {
            return;
        }
        c.length = self.end(p) - c.start;
        for n in 0..count {
            c.offset = (n as f64 * period) as f32;
            c.takes.push(crate::model::Take {
                name: format!("Pass {}", n + 1),
                sample: c.sample.unwrap(),
                offset: c.offset,
                rating: 0,
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_and_passes() {
        let p = Project::default();
        let plan = Plan {
            punch: true,
            looping: true,
            count: 1,
            from: 1,
            to: 3,
            ..Default::default()
        };
        let (song, start, delay) = plan.backing(&p, 0., false);
        assert_eq!(start, 0.);
        assert_eq!(song.loop_start, 4.);
        assert!(delay > 0.);
        let mut c = Clip::new("Vocals", 0., 22.);
        c.sample = Some(0);
        plan.assign(&p, &mut c, (delay * 5.) as f32);
        assert_eq!(c.takes.len(), 2);
        assert_eq!(c.length, 8.);
        assert_eq!(c.offset, (delay * 2.) as f32);
    }
}
