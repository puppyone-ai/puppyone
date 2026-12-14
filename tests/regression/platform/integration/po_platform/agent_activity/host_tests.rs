use super::*;
use crate::platform::agent_activity::{Access, Operation, hook};
use core::prelude::v1::test;

#[test]
fn an_enabled_hook_reports_a_terminal_agents_file_reads_to_its_window() {
    crate::platform::agent_activity::adapters::unit_tests::install_fixture_adapters();
    crate::platform::agent_activity::registration::integration_tests::install_fixture_hooks();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    let registration = Registration {
        home: home.clone(),
        bridge: Bridge {
            dir: dir.path().join("bridge"),
            executable: "/bin/true".into(),
        },
    };
    let host = Host::new(registration, dir.path().join("rt"));
    assert!(
        host.prepare_terminal_session("t1", "codex", &root, "window:1")
            .is_empty()
    );
    assert_eq!(host.set_enrollment("codex", true), Ok(Enrollment::Enabled));
    assert!(
        host.prepare_terminal_session("t1", "claude", &root, "window:1")
            .is_empty()
    );
    let shell = host.prepare_terminal_session("t1", "shell", &root, "window:1");
    let lookup = |key: &str| {
        shell
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    };
    assert!(lookup(env::PROVIDER).is_none());
    assert_eq!(lookup(env::TERMINAL_SESSION_ID).as_deref(), Some("t1"));
    assert!(lookup(env::ENDPOINT).is_some());
    let args = ["--provider".into(), "codex".into()];
    let input = br#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_use_id":"c1","tool_input":{"file_path":"src/a.rs"}}"#;
    let cwd = root.to_string_lossy();
    let send = |endpoint: &str, frame: &str| hook::send(endpoint, frame);
    assert!(hook::forward(&lookup, &args, &input[..], &cwd, send));
    let events = host.events();
    let (owner, event) = events.recv_blocking().unwrap();
    assert_eq!(owner, "window:1");
    assert_eq!(
        (event.phase, event.operation),
        (Phase::Started, Operation::Read)
    );
    assert_eq!(event.targets[0].relative, "src/a.rs");
    assert_eq!(event.targets[0].access, Access::Read);
    assert_eq!(host.snapshot("window:1").len(), 1);
    let forged = |key: &str| {
        if key == env::TOKEN {
            Some("x".repeat(43))
        } else {
            lookup(key)
        }
    };
    let done = br#"{"hook_event_name":"PostToolUse","tool_name":"Read","tool_use_id":"c1","tool_input":{"file_path":"src/a.rs"}}"#;
    assert!(hook::forward(&forged, &args, &done[..], &cwd, send));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(host.snapshot("window:1").len(), 1);
    assert!(hook::forward(&lookup, &args, &done[..], &cwd, send));
    let (_, finished) = events.recv_blocking().unwrap();
    assert_eq!(finished.phase, Phase::Completed);
    assert_eq!(finished.activity_id, event.activity_id);
    host.close_terminal_session("t1");
    assert!(host.snapshot("window:1").is_empty());
}
