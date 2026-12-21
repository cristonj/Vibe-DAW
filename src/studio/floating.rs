//! The layout travels with a project tab. Only startup choices are global.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PanelState {
    pub open: bool,
    pub pinned: bool,
    pub collapsed: bool,
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    /// Stable track identity. A channel index would drift on reorder.
    pub channel: Option<u64>,
    #[serde(skip)]
    pub auto: bool,
}

impl PanelState {
    pub(crate) fn bind(&mut self, track: &mut Track) {
        if track.id.0 == 0 {
            track.id = ObjectId::new();
        }
        self.channel = Some(track.channel_id());
        self.open = true;
    }

    pub(crate) fn track(&self, project: &Project) -> Option<usize> {
        let id = self.channel?;
        project.tracks.iter().position(|t| t.channel_id() == id)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Floating {
    pub(crate) master: PanelState,
    pub(crate) effects: PanelState,
    pub(crate) instrument: PanelState,
    pub(crate) lyrics: PanelState,
    pub(crate) find: PanelState,
}

impl Floating {
    pub(super) fn new(producer: &Producer) -> Self {
        let mut layout = Self::default();
        layout.refresh(producer);
        for panel in [&mut layout.master, &mut layout.lyrics, &mut layout.find] {
            panel.open = panel.auto;
            panel.pinned = panel.auto;
        }
        layout
    }

    pub(super) fn refresh(&mut self, producer: &Producer) {
        [self.master.auto, self.lyrics.auto, self.find.auto] = producer.studio_prefs().auto_panels;
    }

    pub(super) fn auto_flags(&self) -> [bool; 3] {
        [self.master.auto, self.lyrics.auto, self.find.auto]
    }
}

impl Studio {
    pub(super) fn sync_panel_defaults(&mut self, before: [bool; 3]) {
        let mut prefs = self.producer.studio_prefs();
        let current = self.floating.auto_flags();
        if prefs.auto_panels != before {
            // A preferences reset wins over the prior frame's checkboxes.
            self.floating.refresh(&self.producer);
        } else if current != before && self.capture.is_none() {
            prefs.auto_panels = current;
            self.producer.set_studio_prefs(prefs);
        }
    }
}
