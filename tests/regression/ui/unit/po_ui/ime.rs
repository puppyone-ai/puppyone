use super::*;

#[test]
fn function_key_text_is_the_appkit_private_use_block() {
    assert!(is_function_key_text("\u{F700}") && is_function_key_text("\u{F702}\u{F703}"));
    assert!(
        !is_function_key_text("")
            && !is_function_key_text("a\u{F700}")
            && !is_function_key_text("中")
    );
    // Other private-use characters (icon fonts) stay text.
    assert!(!is_function_key_text("\u{E000}"));
    assert_eq!(key_name('\u{F701}').as_deref(), Some("down"));
    assert_eq!(key_name('\u{F70E}').as_deref(), Some("f11"));
    assert_eq!(key_name('\u{F72D}').as_deref(), Some("pagedown"));
    assert_eq!(key_name('\u{F747}'), None);
}
