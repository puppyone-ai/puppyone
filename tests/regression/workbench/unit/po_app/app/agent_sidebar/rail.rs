use super::*;
use core::prelude::v1::test;

#[test]
fn computer_work_is_independent_of_connection_attention_and_badges() {
    let mut m = MachineDescriptor {
        machine: Machine::remote("peer"),
        key: "peer".into(),
        display_name: "Computer".into(),
        identity: ComputerIdentity::local_default(),
        connecting: true,
        creating: false,
        summary: Default::default(),
        entry: None,
        remote_online: Some(true),
        remote_muted: false,
        remote_can_chat: false,
    };
    assert!(!m.working());
    assert_eq!(AgentSidebar::tile_led(&m), Some(TileLed::Connecting));
    m.connecting = false;
    m.summary.running = 1;
    assert!(m.working());
    assert_eq!(AgentSidebar::tile_led(&m), Some(TileLed::Running));
    m.summary.waiting = 1;
    assert_eq!(AgentSidebar::tile_led(&m), Some(TileLed::Waiting));
    assert!(m.working() && m.needs_attention());
    m.summary.waiting = 0;
    m.summary.failed = 1;
    assert_eq!(AgentSidebar::tile_led(&m), Some(TileLed::Failed));
    m.remote_online = Some(false);
    assert!(!m.working() && !m.needs_attention());
    assert_eq!(AgentSidebar::tile_led(&m), None);
    m.creating = true;
    assert!(!m.working());
    assert_eq!(AgentSidebar::tile_led(&m), Some(TileLed::Creating));
}
