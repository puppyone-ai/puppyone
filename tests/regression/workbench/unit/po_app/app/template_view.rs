use super::*;
use core::prelude::v1::test;

#[test]
fn template_toggles_follow_each_share_without_reusing_a_scene() {
    let a = WorkspaceTarget::Remote {
        device_id: "pc".into(),
        folder_id: "docs".into(),
    };
    let b = WorkspaceTarget::Remote {
        device_id: "pc".into(),
        folder_id: "src".into(),
    };
    let mut live = Live::default();
    live.bind_scope(Some(&a));
    live.local = 7;
    live.bind_scope(Some(&b));
    assert_eq!(live.local, 0);
    live.local = 8;
    live.bind_scope(Some(&a));
    assert_eq!(live.local, 7);
    live.clear_toggles();
    live.bind_scope(Some(&b));
    assert_eq!(live.local, 0);
}
