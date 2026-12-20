//! One place to reach session layout, monitor feedback and account controls.
use super::*;

impl Studio {
    fn reset_layout(&mut self, ctx: &Context) {
        self.panes = Default::default();
        self.show_producer = true;
        ctx.data_mut(|data| {
            use containers::panel::PanelState;
            data.remove::<PanelState>(Id::new("producer"));
            for dock in [Dock::Editor, Dock::Mixer, Dock::Automation, Dock::Cues] {
                data.remove::<PanelState>(Id::new(("dock", self.workspace.id, dock, false)));
            }
        });
        ctx.request_repaint();
    }

    pub(super) fn settings_window(&mut self, ctx: &Context) {
        if !self.settings_open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        let mut open = true;
        let mut menu = None;
        let mut cloud = false;
        studio_window(ctx, "Settings", &mut open, 420., |ui| {
            ui.spacing_mut().item_spacing = vec2(10., 8.);
            ui.horizontal(|ui| {
                ui.label(title("Workspace", 15.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            InkButton::new(title("Reset layout", 12.5).color(DIM))
                                .frame_when_inactive(false),
                        )
                        .clicked()
                    {
                        self.reset_layout(ctx);
                    }
                });
            });
            ui.horizontal(|ui| {
                let mut tracks = !self.panes.tracks_hidden;
                let mut editor = !self.panes.collapsed;
                ui.add(switch(&mut tracks, "Track headers", VIOLET));
                ui.add(switch(&mut editor, "Editor", VIOLET));
                ui.add(switch(&mut self.show_producer, "Producer", VIOLET));
                self.panes.tracks_hidden = !tracks;
                self.panes.collapsed = !editor;
            });
            ui.separator();
            ui.label(title("Control sounds", 15.));
            self.sound_options(ui);
            ui.separator();
            ui.label(title("Accounts", 15.));
            let (provider, model, ready) = self.producer.account_summary();
            ui.add(
                Label::new(RichText::new(format!("{provider}   ·   {model}")).color(DIM))
                    .truncate(),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready, InkButton::new("Provider sign-in…"))
                    .on_disabled_hover_text("Finish this request or review first.")
                    .clicked()
                {
                    menu = Some(ProducerSettings::Account);
                }
                if ui
                    .add_enabled(ready, InkButton::new("Model & reasoning…"))
                    .on_disabled_hover_text("Finish this request or review first.")
                    .clicked()
                {
                    menu = Some(ProducerSettings::Models);
                }
                cloud = ui.ink_button("Vibe cloud…").clicked();
            });
        });
        self.settings_open = open && menu.is_none() && !cloud;
        if menu.is_some() {
            self.show_producer = true;
            self.workspace.browser = false;
            self.producer_settings = menu;
            ctx.request_repaint();
        }
        if cloud && let Err(err) = self.projects.open_cloud() {
            self.error = Some(err.to_string());
        }
    }
}
