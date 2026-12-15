use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn safe_integers_follow_number_is_safe_integer() {
    assert!(is_safe_integer(&json!(3)));
    assert!(is_safe_integer(&json!(3.0)));
    assert!(!is_safe_integer(&json!(3.5)));
    assert!(!is_safe_integer(&json!("3")));
    assert!(!is_safe_integer(&json!(9_007_199_254_740_992u64)));
    assert_eq!(number(2.0), json!(2));
    assert!(!truthy(&json!(0)) && !truthy(&json!("")) && truthy(&json!([])));
}

#[test]
fn objects_keep_insertion_order() {
    let value = Obj::new()
        .set("b", 1)
        .set("a", 2)
        .opt::<i64>("c", None)
        .build();
    assert_eq!(stringify(&value), r#"{"b":1,"a":2}"#);
    let mut value = with(&value, "c", 3);
    delete(&mut value, "b");
    assert_eq!(stringify(&value), r#"{"a":2,"c":3}"#);
    assert_eq!(json_byte_length(&json!({"é": 1})), 8);
}

#[test]
fn uri_components_and_bytes_round_trip() {
    assert_eq!(encode_uri_component("a b/é"), "a%20b%2F%C3%A9");
    assert_eq!(decode_uri_component("a%20b%2F%C3%A9").unwrap(), "a b/é");
    assert_eq!(decode_uri_component("%E0%A4%A"), None);
    assert_eq!(as_uint8array(&uint8array(&[1, 2])).unwrap(), vec![1, 2]);
    assert_eq!(as_uint8array(&json!([1, 2])), None);
}
