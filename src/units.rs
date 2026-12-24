//! One way to write each kind of number, so every panel agrees.
//!
//! Places in a song are `MeterMap::place` and note lengths `Snap::length_label`.

/// A real minus is as wide as a plus, so a value holds still when it crosses zero.
pub fn minus(text: String) -> String {
    match text.strip_prefix('-') {
        // Rounding can leave a zero with a sign.
        Some(rest) if !rest.contains(|c: char| ('1'..='9').contains(&c)) => rest.into(),
        Some(rest) => format!("−{rest}"),
        None => text,
    }
}
/// A level or a change in level, to a tenth.
pub fn db(value: f32) -> String {
    format!("{} dB", tenths(value))
}
pub fn tenths(value: f32) -> String {
    minus(format!("{value:.1}"))
}
/// The same with a plus, for a difference.
pub fn signed_db(value: f32) -> String {
    format!("{} dB", signed(value, 1))
}
pub fn signed(value: f32, decimals: usize) -> String {
    let text = minus(format!("{value:+.decimals$}"));
    if text.contains(|c: char| ('1'..='9').contains(&c)) {
        text
    } else {
        text.trim_start_matches('+').into()
    }
}
pub fn percent(share: f32) -> String {
    minus(format!("{:.0}%", share * 100.))
}
/// Loudness of a note the way MIDI counts it.
pub fn velocity(value: f32) -> String {
    format!("{:.0}", (value * 127.).clamp(0., 127.))
}
pub fn read_velocity(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().map(|v| v / 127.)
}
/// A fade or an offset. Below a second it counts in milliseconds, as people say it.
pub fn seconds(value: f64) -> String {
    let ms = (value * 1000.).round();
    if ms == 0. || ms.abs() >= 1000. {
        let text = format!("{:.2}", ms / 1000.);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        minus(format!("{text} s"))
    } else {
        minus(format!("{ms} ms"))
    }
}
/// Reads "250 ms", "1.5 s" or a bare number of seconds.
pub fn read_seconds(text: &str) -> Option<f64> {
    let text = text.trim();
    match text.strip_suffix("ms") {
        Some(ms) => ms.trim().parse::<f64>().ok().map(|v| v / 1000.),
        None => text.trim_end_matches('s').trim().parse().ok(),
    }
}
/// "1 clip" or "3 clips".
pub fn count(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}
/// Minutes and seconds left or used, where a tenth of a second says nothing.
pub fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

#[test]
fn numbers_read_the_same_everywhere() {
    assert_eq!(db(-10.74), "−10.7 dB");
    assert_eq!(db(-0.04), "0.0 dB");
    assert_eq!(signed_db(2.), "+2.0 dB");
    assert_eq!(signed_db(-0.01), "0.0 dB");
    assert_eq!(signed(-12., 0), "−12");
    assert_eq!(percent(0.756), "76%");
    assert_eq!(velocity(1.), "127");
    assert_eq!(read_velocity("127"), Some(1.));
    assert_eq!(count(1, "clip"), "1 clip");
    assert_eq!(count(0, "clip"), "0 clips");
    assert_eq!(minutes(600.4), "10:00");
    for (value, text) in [
        (0., "0 s"),
        (0.005, "5 ms"),
        (1.25, "1.25 s"),
        (10., "10 s"),
    ] {
        assert_eq!(seconds(value), text);
        assert_eq!(read_seconds(text), Some(value));
    }
    assert_eq!(read_seconds("0.3"), Some(0.3));
}
