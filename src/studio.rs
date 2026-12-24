//! Application shell connecting the editors, audio engine and project workspace.

mod actions;
mod app;
mod autoscroll;
mod caption;
mod closed_threads;
pub(crate) mod controllers;
mod dialogs;
mod exports;
mod feedback;
pub(crate) mod floating;
mod footer;
pub(crate) mod ghost;
pub(crate) mod glow;
pub(crate) mod guide;
mod history;
mod import;
mod inserts;
#[cfg(test)]
mod interaction;
pub(crate) mod library;
mod link;
pub(crate) mod loudness;
#[cfg(target_os = "macos")]
pub(crate) mod mac_app;
pub(crate) mod metronome;
mod mix;
mod palette;
mod panes;
pub(crate) mod picker;
mod playback;
mod plugged;
mod projects;
pub(crate) mod prompter;
mod recent;
mod recording;
pub(crate) use recording::{RECORD_SECONDS, Route, dictate, record};
mod score;
pub(crate) use score::{inspect_score, sheet::Setup as SheetSetup};
mod selection;
pub(crate) use selection::EditTarget;
mod settings;
pub(crate) const ZOOM_MIN: f32 = 0.01;
pub(crate) const ZOOM_MAX: f32 = 64.;
pub(crate) mod shortcuts;
mod showcase;
mod storage;
mod tabs;
#[cfg(windows)]
mod taskbar;
mod thread_browser;
mod thread_store;
mod toolbar;
pub(crate) mod typing;
mod update;
mod updater;
mod window_memory;
#[cfg(windows)]
pub(crate) mod windows_frame;
mod workspace;

use crate::skin::*;
use crate::{audio, files, midi, model::*, panel::Producer, units};
use anyhow::Result;
pub use app::{Action, Dock, Studio};
use dialogs::dialog;
pub(crate) use dialogs::studio_window;
pub(crate) use dialogs::{floating_window, notice_window};
use eframe::egui;
use eframe::egui::*;
pub(crate) use feedback::{SoundSettings, dial_sound, press_sound, toggle_sound};
use floating::Floating;
pub(crate) use floating::PanelState;
pub(crate) use glow::{Mark, Place as Edited, ghost, light};
use picker::Dialog;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::Duration,
};
