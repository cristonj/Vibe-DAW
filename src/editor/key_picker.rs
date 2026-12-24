//! Choose a song key from a menu, by typing, or from the notes.
use super::*;
use crate::model::{KeyMode, SongKey};

#[derive(Clone)]
struct Draft {
    text: String,
    /// The key the text was filled in from.
    from: String,
    /// What the notes suggested, once asked.
    heard: Option<Option<SongKey>>,
}

/// Returns the newly chosen key's name.
pub(crate) fn key_picker(ui: &mut Ui, id: Id, now: &str, p: &Project) -> Option<String> {
    let mut chosen = None;
    let key = SongKey::parse(now);
    let mut draft = ui
        .data(|d| d.get_temp::<Draft>(id))
        .filter(|d| d.from == now)
        .unwrap_or(Draft {
            text: now.into(),
            from: now.into(),
            heard: None,
        });
    ui.set_width(250.);
    let typed = field(ui, &mut draft.text, 236., 24).on_hover_text("Type a key");
    if typed.changed() && SongKey::parse(&draft.text).is_some() {
        chosen = Some(draft.text.trim().to_owned());
    }
    if SongKey::parse(&draft.text).is_none() {
        ui.colored_label(AMBER, "Not recognized. Try F# minor or D dorian.");
    }
    ui.add_space(4.);
    let mode = key.map_or(KeyMode::Major, |k| k.mode);
    let size = vec2((236. - 5. * 4.) / 6., 26.);
    for row in 0..2u8 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for root in row * 6..row * 6 + 6 {
                let k = SongKey::new(root, mode);
                let on = key.is_some_and(|k| k.root() == root);
                let button = InkButton::selectable(on, k.root_name())
                    .frame_when_inactive(true)
                    .min_size(size);
                if ui.add_sized(size, button).clicked() {
                    chosen = Some(k.name());
                }
            }
        });
    }
    ui.add_space(4.);
    let half = vec2(116., 24.);
    for pair in KeyMode::ALL.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for &m in pair {
                let on = key.is_some_and(|k| k.mode == m);
                let row =
                    InkButton::selectable(on, RichText::new(m.title()).text_style(TextStyle::Body));
                if ui.add(row.right_text("").min_size(half)).clicked() {
                    chosen = Some(SongKey::new(key.map_or(0, SongKey::root), m).name());
                }
            }
        });
    }
    ui.separator();
    match draft.heard {
        Some(Some(k)) if key == Some(k) => {
            ui.weak(format!("The notes fit {}.", k.name()));
        }
        Some(Some(k)) => {
            if row(ui, format!("Use {}", k.name())) {
                chosen = Some(k.name());
            }
        }
        Some(None) => {
            ui.weak("The notes don't point to one clear key.");
        }
        None => {
            if row(ui, "Detect from notes".into()) {
                draft.heard = Some(crate::edit::detect_key(p));
            }
        }
    }
    if let Some(name) = &chosen {
        draft.from = name.clone();
        if !typed.has_focus() {
            draft.text = name.clone();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
    chosen
}

/// Unlike a menu row, this leaves the menu open to show the result.
fn row(ui: &mut Ui, name: String) -> bool {
    let row = InkButton::selectable(false, name).right_text("");
    ui.add(row.min_size(vec2(236., 24.))).clicked()
}

/// The short form that fits beside the arrangement controls.
pub(crate) fn short_key(key: &str) -> String {
    let Some(k) = SongKey::parse(key) else {
        return key.trim().into();
    };
    let mode = match k.mode {
        KeyMode::HarmonicMinor => "harm. min.",
        KeyMode::MelodicMinor => "mel. min.",
        KeyMode::MajorPentatonic => "maj. pent.",
        KeyMode::MinorPentatonic => "min. pent.",
        mode => mode.name(),
    };
    format!("{} {mode}", k.root_name())
}
