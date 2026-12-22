use super::*;
pub(super) fn timer(seconds: f32) -> String {
    let tenths = (seconds * 10.) as u32;
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

/// The lamp, title and place at the top of a recording window.
pub(super) fn heading(ui: &mut Ui, title: &str, place: String, live: bool) {
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
    let p = ui.painter();
    let left = head.left_center();
    brand_dot(p, Id::new("input lamp"), left + vec2(6., 0.), 5.5);
    let g = p.layout_no_wrap(title.into(), bold(18.), FG);
    p.galley(ink_origin(&g, left + vec2(21., 0.), Align::Min), g, FG);
    let color = if live { FG } else { DIM };
    text(
        p,
        head.right_center(),
        Align2::RIGHT_CENTER,
        place,
        14.,
        color,
    );
    line(
        p,
        head.left_bottom() + vec2(0., 5.),
        head.right_bottom() + vec2(0., 5.),
        BORDER,
    );
    ui.add_space(2.);
}
/// Sound from a microphone or interface, or notes from a keyboard. True when
/// the other one is chosen.
pub(super) fn source_switch(ui: &mut Ui, notes: bool) -> bool {
    ui.horizontal(|ui| {
        let sound = tab(ui, "Microphone or instrument", !notes).clicked();
        let keys = tab(ui, "MIDI keyboard", notes).clicked();
        if notes { sound } else { keys }
    })
    .inner
}

pub(super) fn selector(
    ui: &mut Ui,
    width: f32,
    current: usize,
    count: usize,
    label: impl Fn(usize) -> String,
) -> Option<usize> {
    let name = label(current);
    let hit = ui
        .allocate_ui_with_layout(
            vec2(width, 32.),
            Layout::top_down_justified(Align::Min),
            |ui| {
                ui.add(
                    InkButton::new(&name)
                        .min_size(vec2(width, 32.))
                        .dropdown()
                        .truncate(),
                )
            },
        )
        .inner
        .on_hover_text(name);
    let mut choice = None;
    Popup::menu(&hit).width(width).show(|ui| {
        ScrollArea::vertical()
            .max_height(200.)
            .show_rows(ui, 29., count, |ui, range| {
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for i in range {
                        let name = label(i);
                        if ui
                            .add(
                                InkButton::selectable(i == current, name.clone())
                                    .truncate()
                                    .min_size(vec2(0., 29.)),
                            )
                            .on_hover_text(name)
                            .clicked()
                        {
                            choice = Some(i);
                            ui.close();
                        }
                    }
                });
            });
    });
    choice
}

pub(super) fn meter(ui: &mut Ui, peak: f32, clipped: bool, width: f32) {
    let (bounds, _) = ui.allocate_exact_size(vec2(width, 18.), Sense::hover());
    let p = ui.painter();
    let db = 20. * peak.max(0.0001).log10();
    let value = if clipped {
        "Clip".into()
    } else if db <= -60. {
        "−∞ dB".into()
    } else {
        format!("{db:.1} dB")
    };
    text(
        p,
        bounds.right_center(),
        Align2::RIGHT_CENTER,
        value,
        13.,
        if clipped { PINK } else { FG },
    );
    let bars = Rect::from_min_size(bounds.min, vec2(width - 72., 18.));
    p.rect_filled(bars, 4., BASE);
    let step = (bars.width() - 4.) / 48.;
    for i in 0..48 {
        let threshold = -60. + i as f32 * 1.25;
        let color = if db <= threshold {
            RAISED
        } else if threshold >= -3. {
            PINK
        } else if threshold >= -12. {
            AMBER
        } else {
            MINT
        };
        p.rect_filled(
            Rect::from_min_size(
                bars.min + vec2(3. + i as f32 * step, 3.),
                vec2(step - 2., 12.),
            ),
            1.,
            color,
        );
    }
}
