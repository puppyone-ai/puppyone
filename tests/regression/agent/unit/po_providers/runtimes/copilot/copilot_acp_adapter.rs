use super::*;

#[test]
fn manifest_describes_a_user_billed_acp_runtime() {
    let descriptor = &*COPILOT_RUNTIME_DESCRIPTOR;
    assert!(descriptor.is_object());
    assert_eq!(COPILOT_RUNTIME_MANIFEST["iconKey"], "github-copilot");
    assert_eq!(COPILOT_RUNTIME_MANIFEST["protocol"]["kind"], "acp");
    assert_eq!(
        COPILOT_RUNTIME_MANIFEST["ownership"]["billing"],
        json!(["user-provider"])
    );
}
