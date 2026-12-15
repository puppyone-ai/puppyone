use super::*;
#[test]
fn state_roundtrip_and_oversize_rejection() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.json");
    let value = serde_json::json!({"version":1,"tabs":[]});
    write(&p, &value).unwrap();
    assert_eq!(read(&p).unwrap(), Some(value));
    assert!(write(&p, &Value::String("a".repeat(1024 * 1024))).is_err());
}
