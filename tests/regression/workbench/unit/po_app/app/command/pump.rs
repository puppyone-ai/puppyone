use super::failure_sentence;
use core::prelude::v1::test;

#[test]
fn a_failed_opening_reads_as_a_sentence_not_a_code() {
    crate::localization::set_current("en");
    assert_eq!(
        failure_sentence("workspace-access-denied", Some("workbench_access_denied")),
        crate::localization::t("cloud.message.workspace-access-denied")
    );
    assert!(
        !failure_sentence("workspace-access-denied", Some("workbench_access_denied"))
            .contains('_')
    );
    assert_eq!(
        failure_sentence("no-such-code", Some("some_reason")),
        "some_reason"
    );
}
