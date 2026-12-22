//! Credits shown in the app: the VST Compatible Logo with its notice, and the
//! licenses of everything Vibe is built from. Packages are single files, so
//! the texts travel inside the executable.
use super::label;
use eframe::egui::*;

const TRADEMARK: &str = "VST is a registered trademark of Steinberg Media Technologies GmbH.";

/// Steinberg asks for its unaltered logo beside any mention of VST.
pub fn vst_notice(ui: &mut Ui) {
    let id = Id::new("vst compatible logo");
    let logo = ui.data(|d| d.get_temp::<TextureHandle>(id)).or_else(|| {
        let png = eframe::icon_data::from_png_bytes(include_bytes!("vst/compatible.png")).ok()?;
        let size = [png.width as usize, png.height as usize];
        let image = ColorImage::from_rgba_unmultiplied(size, &png.rgba);
        let logo = ui.ctx().load_texture("vst", image, TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, logo.clone()));
        Some(logo)
    });
    ui.horizontal(|ui| {
        if let Some(logo) = logo {
            let logo = Image::new(&logo).fit_to_exact_size(vec2(72., 47.2));
            ui.add(logo.alt_text("VST Compatible"));
            ui.add_space(4.);
        }
        label(ui, TRADEMARK);
    });
}

fn licenses() -> String {
    format!(
        "{}\n\n{}\n\nInter typeface\n\n{}\n\n{}",
        include_str!("../../LICENSE").trim(),
        include_str!("../../legal/third-party.txt").trim(),
        include_str!("inter/LICENSE.txt").trim(),
        include_str!("../studio/score/OFL.txt").trim()
    )
}

/// What Settings can show in the desktop's own apps.
#[derive(Clone, Copy, PartialEq)]
pub enum Item {
    Folder,
    Skills,
    Licenses,
}
/// Local files are opened by the desktop, never through the HTTP handler.
pub fn open_settings_item(ctx: &Context, item: Item) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Err(err) = launch_item(item) {
            ctx.data_mut(|d| d.insert_temp(Id::new("settings launch error"), err.to_string()));
            ctx.request_repaint();
        }
    });
}

fn launch_item(item: Item) -> std::io::Result<()> {
    let home =
        std::env::home_dir().ok_or_else(|| std::io::Error::other("Home folder unavailable"))?;
    let mut path = home.join(".vibe");
    if item == Item::Skills {
        path.push("skills");
    }
    std::fs::create_dir_all(&path)?;
    let show_licenses = item == Item::Licenses;
    if show_licenses {
        path.push("licenses.txt");
        std::fs::write(&path, licenses())?;
    }
    #[cfg(windows)]
    let program = if show_licenses {
        "notepad.exe"
    } else {
        "explorer.exe"
    };
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(path).spawn()?;
    Ok(())
}

#[test]
fn every_license_travels_with_the_app() {
    let text = licenses();
    for part in [
        "MIT License",
        "Mozilla Public License Version 2.0",
        "Apache License",
        "SIL OPEN FONT LICENSE",
        TRADEMARK,
    ] {
        assert!(text.contains(part), "Missing {part}");
    }
    // Every locked crate that ships is listed; scripts/notices.py --check covers versions.
    assert!(text.contains("\nsymphonia ") && text.contains("https://github.com/pdeljanov"));
}
