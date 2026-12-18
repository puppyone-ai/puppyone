use super::*;
use core::prelude::v1::test;

/// The label stays quiet until 5s, then ticks cleanly on whole seconds.
#[test]
fn a_live_label_is_redrawn_when_it_changes() {
    crate::localization::set_current("en");
    assert_eq!(
        format_live_header_label("agent.activity.thinking", true, 3_400.),
        "Thinking"
    );
    assert_eq!(
        format_live_header_label("agent.activity.thinking", true, 6_800.),
        "Thinking · 6s"
    );
    for ms in [0., 1_234., 5_000., 5_400., 59_990., 61_200., 3_599_000.] {
        let wait = live_label_change(ms).as_secs_f64() * 1000.;
        let label = format_live_header_label("agent.activity.working", true, ms);
        assert_eq!(
            format_live_header_label("agent.activity.working", true, ms + wait - 2.),
            label,
            "{ms}"
        );
        assert_ne!(
            format_live_header_label("agent.activity.working", true, ms + wait + 1.),
            label,
            "{ms}"
        );
    }
}
