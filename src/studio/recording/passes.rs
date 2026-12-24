use super::*;

/// Whether a recording can go into this track.
pub(super) fn takes_sound(t: &Track) -> bool {
    t.sound == Sound::Audio && !t.bus && !t.disabled && t.frozen.is_none()
}
#[derive(Default)]
pub(super) struct Plan {
    pub count: u32,
    pub from: u32,
    pub to: u32,
    pub punch: bool,
    pub looping: bool,
    pub target: Option<usize>,
    pub origin: f32,
    /// A take that joined the song knows where it began.
    pub placed: bool,
}
impl Plan {
    /// Recording between two bars, once or over and over.
    pub fn punch(&mut self, ui: &mut Ui, p: &Project) {
        ui.horizontal(|ui| {
            ui.add(switch(&mut self.punch, "Between bars", MINT));
            if !self.punch {
                self.looping = false;
                return;
            }
            let last = p.meter.bar_at(MAX_BEATS).max(2);
            ui.add(number_key(
                DragValue::new(&mut self.from).range(1..=last - 1),
            ));
            ui.label("and");
            ui.add(number_key(
                DragValue::new(&mut self.to).range(self.from + 1..=last),
            ));
            ui.add(switch(&mut self.looping, "Repeat", MINT));
        });
    }
    /// The menu of tracks a take can go to.
    pub fn target(&mut self, ui: &mut Ui, p: &Project) {
        let title = self
            .target
            .and_then(|i| p.tracks.get(i))
            .map_or("New audio track", |t| t.name.as_str());
        ui.ink_menu_button(title, |ui| {
            if ui.ink_button("New audio track").clicked() {
                self.target = None;
                ui.close();
            }
            for (i, t) in p.tracks.iter().enumerate().filter(|(_, t)| takes_sound(t)) {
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
    }
    pub fn end(&self, p: &Project) -> f32 {
        p.meter.bar_start(self.to.max(1))
    }
    pub fn period(&self, p: &Project, start: f32) -> f64 {
        p.clock().span(start as f64, self.end(p) as f64)
    }
    /// What plays along, and the count-in before `start`.
    pub fn backing(&self, p: &Project, start: f32, music: bool) -> (Project, audio::CountIn) {
        let mut song = p.clone();
        if !music {
            song.tracks.clear();
        }
        song.repeat = self.looping;
        if self.looping {
            song.loop_start = start;
            song.loop_end = self.end(p);
        }
        let bars = self.count;
        (song, audio::CountIn { start, bars })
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
        let (song, count) = plan.backing(&p, 0., false);
        let (first, delay) = count.lead(&p);
        assert_eq!(first, 0.);
        assert_eq!((song.loop_start, song.loop_end), (0., 8.));
        assert_eq!(delay, p.clock().seconds(4.));
        let mut c = Clip::new("Vocals", 0., 22.);
        c.sample = Some(0);
        plan.assign(&p, &mut c, (delay * 5.) as f32);
        assert_eq!(c.takes.len(), 2);
        assert_eq!(c.length, 8.);
        assert_eq!(c.offset, (delay * 2.) as f32);
    }
}
