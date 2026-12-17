use super::*;
use core::prelude::v1::test;

#[test]
fn preferences_roundtrip_preserves_menu_placement_and_defaults_new_fields() {
    let mut p: Preferences = serde_json::from_str(r#"{"locale":"zh-Hans","dark":false}"#).unwrap();
    p.create_new.move_entry(
        crate::features::create_new::Entry::Text,
        crate::features::create_new::Placement::Main,
        0,
    );
    let restored: Preferences = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
    assert_eq!(p, restored);
    assert!(restored.header_changes);
}
