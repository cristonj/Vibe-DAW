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
        "{}\n\n{}\n\nInter typeface\n\n{}",
        include_str!("../../LICENSE").trim(),
        include_str!("../../legal/third-party.txt").trim(),
        include_str!("inter/LICENSE.txt").trim()
    )
}

/// Write the licenses next to Vibe's other files and open them in a text viewer.
pub fn open_licenses() {
    let Some(home) = std::env::home_dir() else {
        return;
    };
    let file = home.join(".vibe").join("licenses.txt");
    if std::fs::create_dir_all(home.join(".vibe")).is_ok()
        && std::fs::write(&file, licenses()).is_ok()
    {
        let _ = webbrowser::open(&file.to_string_lossy());
    }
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
