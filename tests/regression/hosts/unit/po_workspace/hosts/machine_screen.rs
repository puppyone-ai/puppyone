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
