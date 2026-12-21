use super::*;
impl Studio {
    pub(super) fn take_lane(&mut self, ui: &mut Ui) {
        let Some(c) = self.selected_mut().filter(|c| !c.takes.is_empty()) else {
            return;
        };
        let mut remove = None;
        let mut play = None;
        for i in 0..c.takes.len() {
            let t = c.takes[i].clone();
            let active = c.sample == Some(t.sample) && c.offset == t.offset;
            ui.horizontal(|ui| {
                let listen = ui.ink_button("Play").clicked();
                if ui.add(InkButton::selectable(active, &t.name)).clicked() || listen {
                    c.sample = Some(t.sample);
                    c.offset = t.offset;
                    if listen {
                        play = Some(c.start);
                    }
                }
                ui.label("Rating");
                ui.add(DragValue::new(&mut c.takes[i].rating).range(0..=5));
                if ui
                    .add_enabled(c.takes.len() > 1, InkButton::new("Delete"))
                    .clicked()
                {
                    remove = Some((i, active));
                }
            });
        }
        if let Some((i, active)) = remove {
            c.takes.remove(i);
            if active {
                let t = &c.takes[0];
                c.sample = Some(t.sample);
                c.offset = t.offset;
            }
        }
        if let Some(start) = play {
            self.play_from_line(start);
        }
    }
}
