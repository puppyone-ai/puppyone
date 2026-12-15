use super::*;
use core::prelude::v1::test;

fn stops(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| (*k).to_owned()).collect()
}

#[test]
fn the_bar_fills_up_to_the_chosen_stop_and_none_fills_nothing() {
    let claude = stops(&["low", "medium", "high", "xhigh", "max"]);
    let lit: Vec<bool> = (0..5).map(|j| segment_lit(&claude, 2, j)).collect();
    assert_eq!(lit, [true, true, true, false, false]);
    assert!(
        segment_lit(&claude, 0, 0),
        "the lowest stop still fills its segment"
    );

    let codex = stops(&["none", "minimal", "low", "medium", "high", "xhigh"]);
    assert!((0..6).all(|j| !segment_lit(&codex, 0, j)));
    assert!(segment_lit(&codex, 1, 0) && segment_lit(&codex, 1, 1) && !segment_lit(&codex, 1, 2));
}

#[test]
fn a_stops_name_sits_flush_at_the_ends_and_centred_between() {
    assert_eq!(label_align(0, 5), LabelAlign::Start);
    assert_eq!(label_align(2, 5), LabelAlign::Center);
    assert_eq!(label_align(4, 5), LabelAlign::End);
    assert_eq!(label_align(0, 2), LabelAlign::Start);
    assert_eq!(label_align(1, 2), LabelAlign::End);
}
