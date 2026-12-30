//! Verify the installed modules and granted operations independently.
use po_transport::{access::AgentAuthority, protocol::Capability};
use puppyone_server::modules;

#[test]
fn dependency_and_authority_matrix() {
    let installed = modules();
    assert!(installed.valid());
    let mut expected = vec![];
    for (name, enabled) in [
        ("apps", cfg!(feature = "apps")),
        ("execute", cfg!(feature = "execute")),
        ("files", cfg!(feature = "files")),
        ("git", cfg!(feature = "git")),
        ("screen", cfg!(feature = "screen")),
        ("terminal", cfg!(feature = "terminal")),
        ("agent-runtime", cfg!(feature = "agent-runtime")),
    ] {
        if enabled {
            expected.push(name);
        }
    }
    assert_eq!(installed.installed(), expected);
    if cfg!(feature = "full") {
        assert_eq!(installed.profile(), "full");
    }
    if cfg!(feature = "human-agent") && !cfg!(feature = "agent-runtime") {
        assert_eq!(installed.profile(), "human-agent");
    }
    if expected.len() == 1 {
        assert_eq!(
            installed.profile(),
            if cfg!(feature = "apps") {
                "apps-only"
            } else if cfg!(feature = "execute") {
                "execute-only"
            } else {
                "screen-only"
            }
        );
    } else if !cfg!(all(
        feature = "files",
        feature = "git",
        feature = "terminal",
        feature = "screen"
    )) {
        assert_eq!(installed.profile(), "custom");
    }
    for authority in [
        AgentAuthority::CloudOwner,
        AgentAuthority::Guest,
        AgentAuthority::PersonalOwner,
    ] {
        for sandbox in [false, true] {
            for channel in [false, true] {
                let access = installed.folder_access(authority, sandbox, channel);
                if !cfg!(feature = "files") {
                    assert!(!access.read && !access.write);
                }
                assert_eq!(
                    access.allows(Capability::Git),
                    access.write && cfg!(feature = "git") && sandbox
                );
                assert_eq!(
                    access.allows(Capability::Shell),
                    access.write && cfg!(feature = "terminal") && sandbox
                );
                assert_eq!(
                    access.allows(Capability::Agent),
                    access.write
                        && cfg!(feature = "agent-runtime")
                        && channel
                        && (authority != AgentAuthority::Guest || sandbox)
                );
            }
        }
    }
}

#[test]
fn impossible_combinations_are_rejected() {
    let mut invalid = modules();
    invalid.execute = None;
    if invalid.files.is_some() {
        assert!(
            !invalid.valid(),
            "files still requires an execution adapter"
        );
    }
    invalid.screen = None;
    invalid.apps = None;
    assert!(!invalid.valid());
    let mut invalid = modules();
    invalid.agent_runtime = true;
    invalid.files = None;
    assert!(!invalid.valid());
}

#[test]
fn reduced_build_never_reactivates_unavailable_folder_permissions() {
    let mut reduced = modules();
    reduced.git = None;
    reduced.terminal = None;
    reduced.agent_runtime = false;
    let effective = reduced.folder_access(AgentAuthority::CloudOwner, true, true);
    for operation in [Capability::Git, Capability::Shell, Capability::Agent] {
        assert!(!effective.allows(operation));
    }
}

#[test]
fn screen_helper_dispatch_is_only_in_screen_builds() {
    // Missing a display is a safe no-op. No capture, user input or desktop access.
    let check = std::process::Command::new(env!("CARGO_BIN_EXE_puppyone-server"))
        .arg("--puppyone-screen")
        .output()
        .unwrap();
    assert_eq!(check.status.success(), cfg!(feature = "screen"));
}

#[cfg(all(feature = "terminal", feature = "git"))]
#[test]
fn native_tools_never_replace_a_missing_folder_sandbox() {
    use po_server_runtime::process_channel::{FolderSandbox, Run};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let sandbox = std::sync::Arc::new(FolderSandbox {
        mechanism: None,
        home: root.into(),
        app_data: vec![],
        search_path: std::env::var("PATH").unwrap_or_default(),
        temp: vec![],
    });
    let m = modules();
    assert!(m.git.unwrap()(sandbox.clone()).is_none());
    assert_eq!(
        m.terminal.unwrap()(sandbox).prepare(root, &Run::Shell),
        Err("sandbox_unavailable")
    );
}
