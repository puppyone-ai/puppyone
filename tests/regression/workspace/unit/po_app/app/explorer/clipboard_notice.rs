use super::*;
use core::prelude::v1::test;

#[test]
fn notices_say_what_the_product_says_and_last_as_long() {
    let selected = Notice::Selected {
        cut: true,
        count: 2,
    };
    assert_eq!(
        selected.message(),
        tf(
            "workspace.clipboard.selectedCut",
            &[("count", 2usize.into())]
        )
    );
    let working = Notice::Working {
        mode: Mode::Copy,
        count: 3,
    };
    assert_eq!(working.lifetime(), None);
    let done = Notice::Done {
        mode: Mode::Move,
        count: 1,
        target: None,
    };
    assert!(
        done.message()
            .contains(t("workspace.clipboard.workspaceRoot"))
    );
    assert_eq!(done.lifetime(), Some(Duration::from_millis(2600)));
    let failed = Notice::Failed {
        detail: "a.md: denied".into(),
    };
    assert_eq!(failed.lifetime(), Some(Duration::from_millis(6000)));
    assert!(failed.message().contains("a.md: denied"));
}
