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

/// The rows of both recording pages end at the same height, so nothing moves
/// under the pointer when they switch.
pub(super) const TALL: f32 = 452.;
pub(super) const WIDTH: f32 = 412.;

/// The recording options, hung from a fixed line near the top of the window.
/// True when they are put away.
pub(super) fn options<R>(
    ctx: &Context,
    title: &str,
    place: &str,
    content: impl FnOnce(&mut Ui) -> R,
) -> (ModalResponse<R>, bool) {
    let id = Id::new("recording options");
    let room = ctx.screen_rect().height();
    let top = ((room - TALL - 90.) / 2.).max(16.);
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0., top));
    let mut close = false;
    let modal = Modal::new(id)
        .area(area)
        .frame(
            Frame::window(&ctx.style())
                .fill(FLOATING)
                .inner_margin(Margin {
                    left: 18,
                    right: 18,
                    top: 0,
                    bottom: 16,
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            close = dialogs::title_row(ui, title, 18.);
            let left = ui.min_rect().left_top() + vec2(0., 24.);
            text(ui.painter(), left, Align2::LEFT_CENTER, place, 13., DIM);
            ui.spacing_mut().item_spacing = vec2(8., 11.);
            content(ui)
        });
    (modal, close)
}
/// What is shown while a take runs. The song stays in view above it, and
/// everything else waits.
pub(super) fn running<R>(ctx: &Context, content: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R> {
    let id = Id::new("recording bar");
    let area = Modal::default_area(id).anchor(Align2::CENTER_BOTTOM, vec2(0., -46.));
    Modal::new(id)
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .frame(
            Frame::window(&ctx.style())
                .fill(FLOATING)
                .inner_margin(Margin::symmetric(14, 10)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(10., 8.);
            ui.set_width((ctx.screen_rect().width() - 60.).min(640.));
            content(ui)
        })
}
/// The lamp, what is happening and the time, at the left of the bar.
pub(super) fn lamp(ui: &mut Ui, title: &str, time: &str) {
    let p = ui.painter().clone();
    let title = p.layout_no_wrap(title.into(), bold(14.), FG);
    let time = p.layout_no_wrap(time.into(), digits(14.), FG);
    // The time keeps its place while its digits change.
    let size = vec2(20. + title.size().x + 14. + time.size().x.max(58.), 30.);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let left = r.left_center();
    brand_dot(&p, Id::new("input lamp"), left + vec2(6., 0.), 5.5);
    let at = left + vec2(20. + title.size().x + 14., 0.);
    p.galley(
        ink_origin(&title, left + vec2(20., 0.), Align::Min),
        title,
        FG,
    );
    p.galley(ink_origin(&time, at, Align::Min), time, FG);
}
/// Space down to the buttons, which both pages keep in one place.
pub(super) fn settle(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 11.;
    // The cursor counts the gap after the last row, whichever size it was.
    let used = ui.cursor().top() - ui.min_rect().top();
    ui.add_space((TALL - 23. - used).max(0.));
}
pub(super) fn count_in(ui: &mut Ui, count: &mut u32) {
    ui.horizontal(|ui| {
        ui.label("Count-in");
        for (n, label) in [(0, "Off"), (1, "1 bar"), (2, "2 bars")] {
            if choice_key(ui, label, *count == n).clicked() {
                *count = n;
            }
        }
        if audio::muted() {
            ui.colored_label(AMBER, "Speakers muted");
        }
    })
    .response
    .grouped("Count-in");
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
        units::db(db)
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
