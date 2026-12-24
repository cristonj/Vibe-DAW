//! The editor and track headers belong to the window, outside song undo and audio.
use super::guide::place_of;
use super::*;

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Panes {
    pub collapsed: bool,
    pub tracks_hidden: bool,
    pub track_width: Option<f32>,
    pub track_height: Option<f32>,
    pub pitch_height: Option<f32>,
    /// The editor covers the arrangement.
    pub editor_full: bool,
    /// The clip grid, when it differs from the editor grid.
    pub arrange_grid: Option<crate::editor::Snap>,
}

impl Panes {
    pub fn headers(&self, width: f32) -> f32 {
        if self.tracks_hidden {
            // The same inset as the first handle on the automation curve.
            return 10.;
        }
        let default = if width < 790. { 165. } else { 204. };
        self.track_width
            .unwrap_or(default)
            .clamp(152., (width - 400.).clamp(152., 420.))
    }
}

impl Studio {
    pub(super) fn editor_panel(&mut self, ui: &mut Ui) {
        let available = ui.available_height();
        let key = Id::new(("dock", self.workspace.id, self.panes.collapsed));
        let panel = TopBottomPanel::bottom(key).frame(frame(PANEL, 12, 8));
        let full = self.panes.editor_full && !self.panes.collapsed;
        let panel = if full {
            // Its own key, so the divider comes back where it was.
            TopBottomPanel::bottom(Id::new(("dock full", self.workspace.id)))
                .frame(frame(PANEL, 12, 8))
                .exact_height(available)
        } else if self.panes.collapsed {
            panel.exact_height(46.)
        } else {
            // One splitter for the entire tray. The mixer is the tallest
            // minimum, and the arrangement still needs its ruler and one track.
            let min = 244.;
            let initial = (available * 0.41).clamp(min, 390.);
            panel
                .default_height(initial)
                .height_range(min..=(available - 180.).max(min))
                .resizable(true)
        };
        panel.show_inside(ui, |ui| {
            console_panel(ui, crate::mixer::TRAY, PANEL);
            let rect = ui.max_rect();
            if !self.panes.collapsed {
                let whole = rect.expand2(crate::mixer::TRAY);
                self.guide.area(place_of(self.dock), whole);
            }
            ui.set_height(rect.height());
            if !self.panes.collapsed && !full {
                let at = rect.center_top() - vec2(0., 7.);
                ui.painter()
                    .rect_filled(Rect::from_center_size(at, vec2(39., 3.)), 1.5, BORDER);
            }
            self.dock_ui(&mut ui.new_child(UiBuilder::new().id_salt("editor")));
        });
    }
}
