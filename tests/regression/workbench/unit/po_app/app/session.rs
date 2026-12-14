use super::*;
use core::prelude::v1::test;

/// `titlebarDragRegionArchitecture`: the full-screen reveal bar is free
/// of application titles, and leaving full screen restores the title.
#[test]
fn full_screen_shows_no_title_and_leaving_it_restores_one() {
    let app = super::super::windows::application_name();
    assert_eq!(window_title(None, Some("notes"), true), "");
    assert_eq!(window_title(Some("plan.md".into()), None, true), "");
    assert_eq!(
        window_title(None, Some("notes"), false),
        format!("{app} - notes")
    );
    assert_eq!(window_title(None, Some(""), false), app);
    assert_eq!(window_title(None, None, false), app);
    assert_eq!(
        window_title(Some("plan.md".into()), Some("notes"), false),
        "plan.md"
    );
}
