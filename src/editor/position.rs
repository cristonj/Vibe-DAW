//! A place in the song as bar, beat and sixteenth, to drag or type.
use super::*;

/// A length as a note value where it has one, or as beats, to drag or type.
pub(crate) fn length_value(beats: &mut f32) -> DragValue<'_> {
    DragValue::new(beats)
        .speed(0.05)
        .custom_formatter(|v, _| Snap::length_label(v))
        .custom_parser(Snap::read_length)
}

pub(crate) fn position_field(
    ui: &mut Ui,
    beat: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    meter: &MeterMap,
) -> Response {
    let old = *beat;
    let value = DragValue::new(beat)
        .range(range)
        .speed(0.05)
        .custom_formatter(|v, _| meter.place(v as f32))
        .custom_parser(|text| meter.read_place(text).map(f64::from));
    let hit = ui.add(value);
    // The text only names the sixteenth. Leaving it alone keeps the exact place.
    if *beat != old && !hit.dragged() && meter.place(*beat) == meter.place(old) {
        *beat = old;
    }
    hit.on_hover_text("Bar, beat, sixteenth")
}
