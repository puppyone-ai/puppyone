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

#[test]
fn machine_system_marks_cover_desktop_computers_and_missing_platforms() {
    for (platform, icon) in [
        (Some("darwin"), "os-apple"),
        (Some("macos"), "os-apple"),
        (Some("win32"), "os-win"),
        (Some("windows"), "os-win"),
        (Some("linux"), "os-linux"),
        (Some("unknown"), "monitor"),
        (None, "monitor"),
    ] {
        assert_eq!(system_icon(platform), icon);
        assert!(po_ui::assets::embedded(&format!("icons/{icon}.svg")).is_some());
    }
}
