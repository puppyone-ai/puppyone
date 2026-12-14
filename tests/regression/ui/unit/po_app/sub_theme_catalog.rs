use super::*;

#[test]
fn builtin_ids_are_distinct_from_installed_styles() {
    assert_eq!(effective("default.warm"), "default.warm");
    assert_eq!(effective("unknown"), "default.neutral");
    assert_eq!(effective(&style_id("warm")), "default.neutral");
    assert_eq!(style_id("warm"), "style:warm");
}
