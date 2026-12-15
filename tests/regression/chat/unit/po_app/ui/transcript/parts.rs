use super::*;
use core::prelude::v1::test;

/// The label is redrawn right when it changes, never in between.
#[test]
fn a_live_label_is_redrawn_when_it_changes() {
    for ms in [0., 1_234., 59_990., 61_200., 3_599_000.] {
        let wait = live_label_change(ms).as_secs_f64() * 1000.;
        let label = format_timeline_duration(ms);
        assert_eq!(format_timeline_duration(ms + wait - 2.), label, "{ms}");
        assert_ne!(format_timeline_duration(ms + wait + 1.), label, "{ms}");
    }
}
