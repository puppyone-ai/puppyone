use super::*;

#[test]
fn signature_covers_identity_preferences_and_session() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let mut intent = Intent {
        platform: "apns".into(),
        token: "ab".repeat(32),
        approvals: true,
        finished: false,
        activity: String::new(),
        session: String::new(),
        computer: String::new(),
    };
    let owner = "11111111-1111-1111-1111-111111111111";
    let signed = intent.signed(&key, owner, 123, "");
    // Same vector as Cloud's test_rust_registration_vector.
    assert_eq!(
        signed["signature"],
        concat!(
            "1f05c098600c3ccb180b2c54fa952ea6b4baaee02e74abd499794a82bb9b8aa2",
            "79a8e51f78f24ad09bbeb366327f6f7cd8ec90468061f99d38d4e518a34d650d"
        )
    );
    assert!(signed.get("session_id").is_none());
    assert_ne!(
        signed["signature"],
        intent.signed(&key, "other", 123, "")["signature"]
    );
    intent.finished = true;
    assert_ne!(
        signed["signature"],
        intent.signed(&key, owner, 123, "")["signature"]
    );
    intent.activity = "live".into();
    intent.session = "s1".into();
    let live = intent.signed(&key, owner, 124, "device");
    assert_eq!(live["session_id"], "s1");
    assert_ne!(
        live["signature"],
        intent.signed(&key, owner, 124, "other")["signature"]
    );
}
