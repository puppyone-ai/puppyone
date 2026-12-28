use super::*;
use core::prelude::v1::test;
struct FixtureWindow;
impl Render for FixtureWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
/// `projects one consistent identity for the rail and overflow menu`: a
/// terminal tab is titled by its folder; its accessible label names the
/// session's number in its project, the CLI it runs, its folder and its
/// status; the overflow detail is the folder and status.
#[gpui::test]
fn a_terminal_tab_names_its_session_cli_folder_and_status(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let root = std::path::Path::new("/workspace/my private");
    let other = std::path::Path::new("/workspace/other");
    assert_eq!(
        [next_ordinal(root), next_ordinal(root), next_ordinal(other)],
        [1, 2, 1]
    );
    let window = cx.add_window(|_, _| FixtureWindow);
    let view = window
        .update(cx, |_, window, cx| {
            cx.new(|cx| {
                TerminalView::start(
                    |wake| crate::platform::terminal::Terminal::bridged(wake).0,
                    false,
                    window,
                    cx,
                )
            })
        })
        .unwrap();
    let tab = |runtime| TerminalItem {
        view: view.clone(),
        title: path_label(root),
        runtime,
        root: root.to_string_lossy().into_owned(),
        ordinal: 2,
        ephemeral: false,
    };
    let codex = cx.update(|cx| tab(Some(Runtime::from_static("codex"))).snapshot(cx));
    assert_eq!(codex.title, "my private");
    assert_eq!(
        codex.accessible_label,
        "Terminal 2 — Codex — /workspace/my private — Running"
    );
    assert_eq!(codex.detail.as_deref(), Some("my private — Running"));
    let shell = cx.update(|cx| tab(None).snapshot(cx));
    assert_eq!(
        shell.accessible_label,
        "Terminal 2 — Shell — /workspace/my private — Running"
    );
}
#[gpui::test]
fn a_native_terminal_rejects_an_unregistered_inventory_entry_before_executing_its_cached_path(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let directory = tempfile::tempdir().unwrap();
    let binary = directory.path().join("fake-cli");
    std::fs::write(&binary, "#!/bin/sh\n: > \"${0}.ran\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let window = cx.add_window(|_, _| FixtureWindow);
    let terminal = window
        .update(cx, |_, window, cx| {
            TerminalItem::launch(
                directory.path().into(),
                Some(Installation {
                    runtime: Runtime::from_static("codex"),
                    id: "unregistered-inventory-entry",
                    label: "Stale fixture".into(),
                    executable: binary.clone(),
                    chat: true,
                }),
                window,
                cx,
            )
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let status = terminal.view.read_with(cx, |v, _| v.status());
        if matches!(status, SessionStatus::Error | SessionStatus::Exited) {
            assert_eq!(status, SessionStatus::Error);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "terminal did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        !directory.path().join("fake-cli.ran").exists(),
        "a cached UI path must never become a process authority"
    );
}
#[test]
fn terminal_launch_preserves_verified_prefix_and_discovery_environment_without_reordering_path() {
    let launch = po_client::application::local_agent_ports::TerminalAgentLaunch {
        executable_path: "/fixture/cursor".into(),
        display_name: "Cursor Agent".into(),
        args: vec!["agent".into(), "literal $(touch ignored)".into()],
        environment: [
            ("PATH".into(), "/bin:/fixture:/usr/bin".into()),
            ("VENDOR_MODE".into(), "managed".into()),
        ]
        .into(),
    };
    let command = launch.into_command();
    assert_eq!(command.executable, PathBuf::from("/fixture/cursor"));
    assert_eq!(command.arguments, ["agent", "literal $(touch ignored)"]);
    let environment: std::collections::BTreeMap<_, _> = command.environment.into_iter().collect();
    assert_eq!(environment["VENDOR_MODE"], "managed");
    assert_eq!(environment["PATH"], "/bin:/fixture:/usr/bin");
}
