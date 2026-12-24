//! Update controls: the Updates section in Settings and the footer button
//! that appears when a new Vibe is available.

use super::*;
use crate::updates::AppUpdate;

impl Studio {
    /// The Updates section of Settings. Returns true when the musician asks
    /// to restart into a downloaded update.
    pub(super) fn update_controls(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        let mut restart = false;
        ui.horizontal(|ui| {
            ui.label(title("Updates", 15.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = matches!(
                    self.updates.app(),
                    AppUpdate::Checking | AppUpdate::Downloading(..)
                );
                if ui
                    .add_enabled(
                        !busy,
                        InkButton::new(title("Check now", 12.5).color(DIM))
                            .frame_when_inactive(false),
                    )
                    .clicked()
                {
                    self.updates.check(&ctx);
                }
            });
        });

        // Vibe itself.
        let app = self.updates.app();
        update_row(
            ui,
            &format!("Vibe {}", env!("CARGO_PKG_VERSION")),
            |ui| match &app {
                AppUpdate::Idle => {
                    status(ui, "Not checked yet", DIM);
                }
                AppUpdate::Checking => {
                    ui.spinner();
                    status(ui, "Checking…", DIM);
                }
                AppUpdate::UpToDate => {
                    status(ui, "Up to date", MINT);
                }
                AppUpdate::Available(version) => {
                    if ui
                        .add(
                            InkButton::new(format!("Update to {version}"))
                                .leading(Icon::Update, MINT),
                        )
                        .clicked()
                    {
                        self.updates.download(&ctx);
                    }
                }
                AppUpdate::Downloading(version, progress) => {
                    ui.add(
                        ProgressBar::new(*progress)
                            .desired_width(120.)
                            .desired_height(6.)
                            .fill(ACCENT),
                    );
                    status(ui, &format!("Downloading {version}"), DIM);
                }
                AppUpdate::Ready(version) => {
                    restart = ui
                        .add(
                            InkButton::new(title("Restart to update", 13.).color(BASE))
                                .leading(Icon::Update, BASE)
                                .fill(ACCENT),
                        )
                        .on_hover_text(format!(
                            "Saves your work, installs {version} and reopens Vibe."
                        ))
                        .clicked();
                }
                AppUpdate::Handoff(version) => {
                    status(
                        ui,
                        &format!("Finish installing {version} in your software installer"),
                        DIM,
                    );
                }
                AppUpdate::Failed(error) => {
                    if ui.ink_button("Try again").clicked() {
                        self.updates.check(&ctx);
                    }
                    ui.add(Label::new(RichText::new(error).color(AMBER).size(12.)).truncate())
                        .on_hover_text(error);
                }
            },
        );

        let mut prefs = self.producer.studio_prefs();
        if ui
            .add(switch(
                &mut prefs.check_updates,
                "Check for Vibe updates at launch",
                ACCENT,
            ))
            .changed()
        {
            self.producer.set_studio_prefs(prefs);
        }
        restart
    }

    /// Hand the verified package to the installer and close the studio the
    /// usual way, so unsaved work is saved or confirmed first.
    pub(super) fn restart_to_update(&mut self, ctx: &Context) {
        match self.updates.install(ctx) {
            Ok(true) => self.queue(Action::Close),
            Ok(false) => self.status = "Finish the update in your software installer.".into(),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// A compact footer button shown only while an update needs attention.
    pub(super) fn update_badge(&mut self, ui: &mut Ui) {
        let text = match self.updates.app() {
            AppUpdate::Available(version) => format!("Update to {version}"),
            AppUpdate::Downloading(_, progress) => {
                format!("Downloading · {:.0}%", progress * 100.)
            }
            AppUpdate::Ready(_) => "Restart to update".to_owned(),
            _ => return,
        };
        let hit = ui.add(
            InkButton::new(title(text, 12.))
                .leading(Icon::Update, MINT)
                .small()
                .min_size(vec2(0., 23.)),
        );
        if hit.clicked() {
            match self.updates.app() {
                AppUpdate::Available(_) => self.updates.download(ui.ctx()),
                AppUpdate::Ready(_) => self.restart_to_update(&ui.ctx().clone()),
                _ => self.settings_open = true,
            }
        }
    }
}

/// One update row: the product and version on the left, its action on the right.
fn update_row(ui: &mut Ui, name: &str, action: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.);
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), action);
    });
}

fn status(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(RichText::new(text).size(12.5).color(color));
}
