use super::*;

#[test]
fn never_fall_back_to_another_display_when_the_selected_monitor_is_removed() {
    let caps = ScreenCapabilities {
        displays: vec![DisplayInfo { id: "main".into() }],
        control: false,
    };
    assert_eq!(caps.select(None).unwrap().id, "main");
    assert_eq!(caps.select(Some("detached")), None);
    assert!(!caps.control);
}

#[test]
fn ambiguous_or_empty_display_fails_closed() {
    let mut caps = ScreenCapabilities::default();
    for id in ["A", "B", "A", ""] {
        caps.displays.push(DisplayInfo { id: id.into() });
    }
    assert!(caps.select(None).is_none());
    assert!(caps.select(Some("A")).is_none());
    assert!(caps.select(Some("")).is_none());
    assert_eq!(caps.select(Some("B")).unwrap().id, "B");
}
