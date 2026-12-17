use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn primitive_checks_match_the_product_messages() {
    assert_eq!(
        required_string(Some(&json!("  ")), "prompt", 10)
            .unwrap_err()
            .0,
        "Invalid Agent contract: prompt must not be empty."
    );
    assert_eq!(required_string(Some(&json!(" a ")), "x", 10).unwrap(), "a");
    assert_eq!(
        required_string_with(Some(&json!(" a ")), "x", 10, StringRule::VERBATIM).unwrap(),
        " a "
    );
    assert!(required_string(Some(&json!("😀😀")), "x", 3).is_err());
    assert!(assert_runtime_id(Some(&json!("codex")), "r").is_ok());
    assert!(assert_runtime_id(Some(&json!("C")), "r").is_err());
    assert_eq!(optional_opaque_id(None, "x").unwrap(), None);
    assert!(optional_opaque_id(Some(&Value::Null), "x").is_err());
    assert_eq!(
        optional_nullable_opaque_id(Some(&Value::Null), "x").unwrap(),
        Some(Value::Null)
    );
    assert!(non_negative_integer(Some(&json!(-1)), "n").is_err());
    assert!(positive_integer(Some(&json!(0)), "n").is_err());
    assert_eq!(
        enum_value(Some(&json!("b")), "e", &["a", "c"])
            .unwrap_err()
            .0,
        "Invalid Agent contract: e must be one of a, c."
    );
}
