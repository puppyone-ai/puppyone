use super::*;
use core::prelude::v1::test;

#[test]
fn json_is_shown_as_the_product_formats_it() {
    assert_eq!(
        format_json(r#"{"b":1,"a":[1, {"x" : "a,b:{}"}],"e":{},"f":[ ]}"#).unwrap(),
        "{\n  \"b\": 1,\n  \"a\": [\n    1,\n    {\n      \"x\": \"a,b:{}\"\n    }\n  ],\n  \"e\": {},\n  \"f\": []\n}"
    );
    assert_eq!(format_json(r#""a\"b""#).unwrap(), r#""a\"b""#);
    assert_eq!(format_json("42").unwrap(), "42");
    // Blank, invalid and JSON Lines text stays.
    assert_eq!(format_json("  "), None);
    assert_eq!(format_json("{\"a\":"), None);
    assert_eq!(format_json("{}\n{}"), None);
    // Already formatted text needs nothing; other viewers normalize nothing.
    let formatted = format_json(r#"{"a":1}"#).unwrap();
    assert_eq!(normalize("json", &formatted), None);
    assert_eq!(normalize("text", r#"{"a":1}"#), None);
}
