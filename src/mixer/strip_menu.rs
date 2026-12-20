use super::*;
impl Studio {
    pub(super) fn strip_menu(&mut self, hit: &Response, i: usize, master: bool) {
        hit.context_menu(|ui| {
            if master {
                if menu_item(ui, "Reset volume to 0 dB", None) {
                    self.project.master_db = 0.;
                }
                return;
            }
            let t = &mut self.project.tracks[i];
            ui.label("Rename track");
            if ui.text_edit_singleline(&mut t.name).lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter))
            {
                ui.close();
            }
            if menu_item(ui, "Reset volume to 0 dB", None) {
                t.volume_db = 0.;
            }
            if menu_item(ui, "Center pan", None) {
                t.pan = 0.;
            }
            if menu_item(ui, if t.mute { "Unmute" } else { "Mute" }, None) {
                t.mute ^= true;
            }
            if menu_item(ui, if t.solo { "Unsolo" } else { "Solo" }, None) {
                t.solo ^= true;
            }
            ui.separator();
            if menu_item(ui, "Add insert/effect…", None) {
                self.inserts.add_effect(t);
            }
            if menu_item(
                ui,
                "Clear inserts",
                t.inserts.is_empty().then_some("No inserts"),
            ) {
                t.inserts.clear();
            }
            ui.horizontal(|ui| {
                ui.label("Color");
                for j in 0..6 {
                    let c = color(j);
                    if ui
                        .add(InkButton::new(" ").fill(c).min_size(Vec2::splat(16.)))
                        .clicked()
                    {
                        t.strip_color = Some([c.r(), c.g(), c.b()]);
                        ui.close();
                    }
                }
            });
        });
    }
}
