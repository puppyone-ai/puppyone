use super::*;
use crate::platform::agent_activity::{Access, Operation, PublicTarget};
use core::prelude::v1::test;
fn event(id: &str, provider: &str, operation: Operation, phase: Phase, at: u64) -> PublicEvent {
    PublicEvent {
        activity_id: id.into(),
        provider_id: provider.into(),
        terminal_session_id: "t".into(),
        phase,
        operation,
        targets: vec![PublicTarget {
            relative: "src/a.rs".into(),
            access: Access::Write,
        }],
        occurred_at: at,
        root: "/repo".into(),
    }
}
#[gpui::test]
fn claims_project_onto_their_window_and_file(cx: &mut TestAppContext) {
    // Provider names come from the registry the app fills at start.
    po_provider_catalog::install();
    let store = cx.new(|_| AgentPresence::default());
    let file = Path::new("src/a.rs");
    store.update(cx, |s, cx| {
        s.apply(
            "w1".into(),
            event("1", "claude", Operation::Read, Phase::Started, 1),
            cx,
        );
        s.apply(
            "w1".into(),
            event("2", "codex", Operation::Write, Phase::Completed, 2),
            cx,
        );
        s.apply(
            "w2".into(),
            event("3", "pi", Operation::Write, Phase::Started, 3),
            cx,
        );
    });
    store.read_with(cx, |s, _| {
        let p = s.projection("w1", Path::new("/repo"), file).unwrap();
        // Writing outranks a running read.
        assert_eq!(p.primary.provider, "Codex");
        assert!(!p.primary.reading && !p.primary.active);
        assert_eq!(p.additional, 1);
        assert!(s.projection("w1", Path::new("/other"), file).is_none());
        assert!(
            s.projection("w1", Path::new("/repo"), Path::new("src/b.rs"))
                .is_none()
        );
        assert_eq!(
            s.projection("w2", Path::new("/repo"), file)
                .unwrap()
                .primary
                .provider,
            "Pi Agent"
        );
    });
    // A finished claim lingers, then goes; a cancelled one goes at once.
    cx.executor().advance_clock(COMPLETED_LINGER);
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        assert_eq!(
            s.projection("w1", Path::new("/repo"), file)
                .unwrap()
                .additional,
            0
        );
        s.apply(
            "w1".into(),
            event("1", "claude", Operation::Read, Phase::Cancelled, 4),
            cx,
        );
        assert!(s.projection("w1", Path::new("/repo"), file).is_none());
    });
}
