use super::*;
use core::prelude::v1::test;

#[test]
fn rapid_machine_switches_fence_stale_generations_and_keep_latest_intent() {
    let mut ctx = ActiveContext::default();
    let g1 = ctx.activate_card(
        "card-local".into(),
        WorkspaceTarget::Local(PathBuf::from("/tmp/proj")),
    );
    assert_eq!(ctx.machine(), &ConnectionTarget::Local);
    assert_eq!(ctx.intent(), &ContextIntent::ShowCard("card-local".into()));
    assert!(ctx.matches_local(Path::new("/tmp/proj")));
    assert!(!ctx.matches_cloud("cloud-a"));

    let g2 = ctx.activate_card("card-a".into(), WorkspaceTarget::Cloud("cloud-a".into()));
    assert!(g2 > g1);
    assert!(!ctx.is_current(g1), "superseded local nav is fenced");
    assert!(ctx.is_current(g2));
    assert!(ctx.matches_cloud("cloud-a"));
    assert_eq!(ctx.card(), Some("card-a"));

    let g3 = ctx.activate_card("card-b".into(), WorkspaceTarget::Cloud("cloud-b".into()));
    assert!(g3 > g2);
    assert!(
        !ctx.is_current(g2),
        "late Cloud A completion cannot hijack Cloud B"
    );
    assert!(ctx.is_current(g3));
    assert!(ctx.matches_cloud("cloud-b"));
    assert_eq!(ctx.intent(), &ContextIntent::ShowCard("card-b".into()));

    let g4 = ctx.activate_card(
        "card-remote".into(),
        WorkspaceTarget::Remote {
            device_id: "dev-a".into(),
            folder_id: "folder-a".into(),
        },
    );
    assert!(g4 > g3);
    assert_eq!(ctx.machine(), &ConnectionTarget::remote("dev-a"));
    assert!(ctx.matches_remote("dev-a", "folder-a"));
    assert!(!ctx.matches_cloud("cloud-b"));
}

#[test]
fn explicit_new_draft_is_distinct_from_showing_an_existing_card() {
    let mut ctx = ActiveContext::default();
    ctx.activate_new_draft(
        Some("draft-1".into()),
        WorkspaceTarget::Cloud("cloud-a".into()),
    );
    assert_eq!(ctx.intent(), &ContextIntent::NewDraft);
    assert_eq!(ctx.hosted_project(), Some("cloud-a"));

    ctx.activate_card("hist-1".into(), WorkspaceTarget::Cloud("cloud-b".into()));
    assert_eq!(ctx.intent(), &ContextIntent::ShowCard("hist-1".into()));
    assert_eq!(ctx.hosted_project(), Some("cloud-b"));
}
