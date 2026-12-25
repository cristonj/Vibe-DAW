//! Native application entry point and platform shortcut labels.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// egui maps the Command modifier to the platform's primary shortcut key.
#[cfg(target_os = "macos")]
macro_rules! shortcut {
    ($prefix:literal, "Y") => { concat!($prefix, "Cmd+Shift+Z") };
    ($prefix:literal, $key:literal $(, $tail:literal)?) => { concat!($prefix, "Cmd+", $key $(,$tail)?) };
}
#[cfg(not(target_os = "macos"))]
macro_rules! shortcut {
    ($prefix:literal, $key:literal $(, $tail:literal)?) => { concat!($prefix, "Ctrl+", $key $(,$tail)?) };
}

mod audio;
mod automation;
mod clock;
mod dsp;
mod edit;
mod editor;
mod fetch;
mod files;
mod midi;
mod mixer;
mod model;
mod panel;
mod parallel;
#[cfg(test)]
mod performance;
mod plugins;
mod producer;
#[cfg(test)]
mod provider_smoke;
mod providers;
mod skin;
mod speech;
mod stems;
mod studio;
pub mod suggest;
#[cfg(test)]
mod tests;
mod units;
mod updates;
mod versions;
mod work;

use eframe::egui;

pub(crate) const MIN_WINDOW_SIZE: [f32; 2] = [800., 620.];

/// `VIBE_CAPTURE_SIZE=1000x680`, for a capture on a display of another scale.
fn capture_size() -> Option<[f32; 2]> {
    std::env::var_os("VIBE_SCREENSHOT")?;
    let size = std::env::var("VIBE_CAPTURE_SIZE").ok()?;
    let (w, h) = size.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

fn main() -> eframe::Result {
    // Producer's official client starts this mode to reach the tools of the open song.
    if std::env::args().nth(1).as_deref() == Some(providers::tools::FLAG) {
        if let Err(e) = providers::tools::relay() {
            eprintln!("{e:#}");
            std::process::exit(1)
        }
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(speech::FLAG) {
        speech::listen();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(stems::FLAG) {
        stems::work();
        return Ok(());
    }
    // One plug-in, loaded here so that a crash cannot reach the open song.
    if std::env::args().nth(1).as_deref() == Some(plugins::SURVEY) {
        if let Err(e) = plugins::check() {
            eprintln!("{e:#}");
            std::process::exit(1)
        }
        return Ok(());
    }
    // Test captures never read or update the musician's window and panel layout.
    let scratch = std::env::var_os("VIBE_SCREENSHOT")
        .map(|_| tempfile::tempdir().expect("isolated screenshot layout"));
    #[cfg(windows)]
    let launch = scratch.is_none().then(studio::windows_frame::launch_hook);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../site/icon-192.png"))
        .expect("embedded icon");
    let mut options = eframe::NativeOptions {
        #[cfg(windows)]
        window_builder: launch,
        persistence_path: scratch
            .as_ref()
            .map(|folder| folder.path().join("ui.ron"))
            .or_else(|| std::env::home_dir().map(|home| home.join(".vibe/ui.ron"))),
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("Vibe  ·  ", env!("CARGO_PKG_VERSION")))
            .with_inner_size(
                if std::env::var_os("VIBE_SCREENSHOT").is_some()
                    && std::env::var_os("VIBE_NARROW").is_some()
                {
                    MIN_WINDOW_SIZE
                } else if let Some(size) = capture_size() {
                    size
                } else if std::env::var_os("VIBE_COMPACT").is_some() {
                    [1000., 680.]
                } else {
                    [1440., 900.]
                },
            )
            .with_min_inner_size(MIN_WINDOW_SIZE)
            .with_decorations(!cfg!(any(windows, target_os = "linux")))
            // Let macOS keep its traffic lights, but draw the studio beneath them.
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_fullsize_content_view(true)
            .with_icon(icon)
            // Linux desktops find the icon by the name of the desktop file.
            .with_app_id("org.vibedaw.Vibe"),
        ..Default::default()
    };
    if scratch.is_some() {
        options.viewport = capture_window(options.viewport);
    }
    #[cfg(target_os = "macos")]
    studio::mac_app::install();
    let result = eframe::run_native(
        "Vibe",
        options,
        Box::new(|cc| Ok(Box::new(studio::Studio::new(cc)))),
    );
    providers::close();
    versions::drain();
    result
}

/// Captures render beyond the desktop and never take focus from the musician.
fn capture_window(v: egui::ViewportBuilder) -> egui::ViewportBuilder {
    v.with_active(false)
        .with_taskbar(false)
        .with_position([-20_000., -20_000.])
        .with_clamp_size_to_monitor_size(false)
}
