//! The editor and track headers belong to the window, outside song undo and audio.
use super::*;

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub(crate) struct Panes {
    pub collapsed: bool,
    pub tracks_hidden: bool,
    pub track_width: Option<f32>,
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
        let key = Id::new(("dock", self.workspace.id, self.dock, self.panes.collapsed));
        let panel = TopBottomPanel::bottom(key).frame(frame(PANEL, 12, 8));
        let panel = if self.panes.collapsed {
            panel.exact_height(46.)
        } else {
            // Each editor keeps its own expanded height. Reserve enough room for
            // the pinned ruler and at least one track when the editor is tall.
            let (initial, min) = match self.dock {
                Dock::Cues => ((available * 0.46).clamp(270., 520.), 148.),
                Dock::Mixer => ((available * 0.41).clamp(244., 390.), 244.),
                Dock::Automation => ((available * 0.41).clamp(244., 390.), 209.),
                Dock::Editor => ((available * 0.41).clamp(244., 390.), 157.),
            };
            panel
                .default_height(initial)
                .height_range(min..=(available - 180.).max(min))
                .resizable(true)
        };
        panel.show_inside(ui, |ui| {
            console_panel(ui, vec2(12., 8.), PANEL);
            let rect = ui.max_rect();
            ui.set_height(rect.height());
            if !self.panes.collapsed {
                let at = rect.center_top() - vec2(0., 7.);
                ui.painter()
                    .rect_filled(Rect::from_center_size(at, vec2(39., 3.)), 1.5, BORDER);
            }
            self.dock_ui(&mut ui.new_child(UiBuilder::new().id_salt("editor")));
        });
    }
}
