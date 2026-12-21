use super::*;

#[test]
fn positions_count_bars_and_beats_from_one() {
    let map = MeterMap::default();
    assert_eq!(bar_beat(&map, 0.), (1, 1.));
    assert_eq!(bar_beat(&map, 8.), (3, 1.));
    assert_eq!(bar_beat(&map, 9.5), (3, 2.5));
    assert_eq!(bar_beat(&map, 3.9999), (2, 1.));
    assert_eq!(bar_beat(&map, MAX_BEATS), (1025, 1.));
    assert_eq!(bar_beat(&map, -3.), (1, 1.));
    assert_eq!(start_at(&map, 1, 1.), 0.);
    assert_eq!(start_at(&map, 3, 2.5), 9.5);
    assert_eq!(start_at(&map, 0, 0.), 0.);
    assert_eq!(start_at(&map, 1025, 4.5), MAX_BEATS);
}
#[test]
fn positions_survive_a_round_trip() {
    let map = MeterMap::default();
    for n in 0..=4096 * 16 {
        let start = n as f32 / 16.;
        let (bar, beat) = bar_beat(&map, start);
        assert!((1.0..5.).contains(&beat));
        assert!((start_at(&map, bar, beat) - start).abs() < 0.001, "{start}");
    }
}
#[test]
fn places_match_the_transport() {
    let map = MeterMap::default();
    assert_eq!(place(&map, 0.), "1.1");
    assert_eq!(place(&map, 9.), "3.2");
    assert_eq!(place(&map, 9.5), "3.2.3");
    assert_eq!(place(&map, 11.75), "3.4.4");
    assert_eq!(spoken(&map, 9.333), "bar 3, beat 2.333");
}
#[test]
fn meter_cue_positions_use_the_beat_unit_at_the_target_bar() {
    let map =
        MeterMap::from_starts([(4., Signature::new(7, 8)), (7.5, Signature::new(3, 4))]).unwrap();
    assert_eq!(bar_beat(&map, 7.25), (2, 7.5));
    assert_eq!(place(&map, 7.25), "2.7.2");
    assert_eq!(start_at(&map, 2, 7.5), 7.25);
    assert_eq!(start_at(&map, 3, 2.5), 9.);
    assert!(start_at(&map, 3, 7.5) < map.bar_start(4));
}
#[test]
fn text_limit_counts_bytes_without_splitting_characters() {
    assert_eq!(fit("naïve", 3), "na");
    assert_eq!(fit("naïve", 4), "naï");
    assert_eq!(fit("🎹", 3), "");
    let full = "a".repeat(TEXT_LIMIT - 5);
    let mut draft = Draft(Cow::Borrowed(&full));
    assert_eq!(draft.insert_text("🎹🎹", 0), 1);
    assert_eq!(draft.0.len(), TEXT_LIMIT - 1);
    assert_eq!(draft.insert_text("é", 0), 0);
    assert!(draft.0.starts_with("🎹a"));
    draft.delete_char_range(0..1);
    assert_eq!(draft.0, full);
}
#[test]
fn rows_sort_by_position_and_hold_still_while_moving() {
    let cue = |start| Cue::new(start, String::new(), false);
    let mut view = Workspace::default();
    let mut cues: SharedList<Cue> = vec![cue(8.), cue(0.), cue(4.)].into();
    view.arrange(&cues);
    assert_eq!(view.order, [1, 2, 0]);
    assert_eq!(view.after_removing(1), 1);
    assert_eq!(view.after_removing(0), 1);
    view.adjusting = true;
    cues[1].start = 12.;
    view.arrange(&cues);
    assert_eq!(view.order, [1, 2, 0]);
    view.adjusting = false;
    view.arrange(&cues);
    assert_eq!(view.order, [2, 0, 1]);
}
