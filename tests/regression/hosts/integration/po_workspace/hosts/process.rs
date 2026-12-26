use super::*;

#[test]
fn the_login_entry_runs_this_program_as_the_host() {
    let temp = tempfile::tempdir().unwrap();
    let start = Autostart::mac(temp.path(), Path::new("/Applications/Puppy <One>.app/x"));
    let plist = &start.contents;
    assert!(plist.contains("<string>--puppyone-server</string>"));
    assert!(plist.contains("Puppy &lt;One&gt;"));
    if start.supported() {
        assert!(!start.enabled());
        assert!(start.set(true));
        assert!(start.enabled());
        assert!(!start.set(false));
    }
    assert_eq!(state_dir(Path::new("/d")), Path::new("/d/host-service"));
}

#[test]
fn desktop_login_entries_quote_paths_and_preserve_other_installations() {
    let temp = tempfile::tempdir().unwrap();
    let linux = Autostart::xdg(temp.path(), Path::new("/opt/Puppy One/100%/app"));
    assert!(
        linux
            .contents
            .contains(r#"Exec="/opt/Puppy One/100%%/app" --puppyone-server"#)
    );
    assert!(linux.set(true));
    let other = Autostart::xdg(temp.path(), Path::new("/other/app"));
    assert!(!other.set(false));
    assert!(!other.set(true));
    assert!(linux.enabled());
    assert!(!linux.set(false));
    assert!(!Autostart::xdg(temp.path(), Path::new("/bin/foo\nBar")).supported());
    let win = Autostart::windows(Path::new(r"C:\Program Files\PuppyOne\App.exe"));
    assert_eq!(
        win.contents,
        r#""C:\Program Files\PuppyOne\App.exe" --puppyone-server"#
    );
    assert!(!Autostart::windows(Path::new("bad\"path")).supported());
}

fn memory_keys() -> super::super::service::Keys {
    Arc::new(|| {
        Box::new(super::super::identity::MemoryKeys::default())
            as Box<dyn super::super::identity::KeyStore>
    })
}

/// The desktop's Host shares folders only inside the rollout; a
/// headless one is started on purpose and always does.
#[test]
fn a_host_shares_only_inside_the_rollout() {
    assert!(!shares(true, false));
    assert!(shares(true, true));
    assert!(shares(false, false));
}

/// Outside the rollout the Host still runs (this computer's Agents live
/// in it) but shares nothing: it answers its status, takes pausing and
/// stopping, ignores the Cloud it is told, refuses every sharing method,
/// and never connects; the Host process's own methods still answer.
#[test]
fn a_host_that_does_not_share_still_answers_and_refuses_sharing() {
    let temp = tempfile::tempdir().unwrap();
    let host = ServerService::new(
        state_dir(temp.path()),
        vec![],
        "0.6.0",
        None,
        memory_keys(),
        None,
    );
    host.set_sharing_available(false);
    host.add_methods(Arc::new(|method, _| {
        (method == "modelConnectionsChanged").then(|| Ok(serde_json::json!(true)))
    }));
    let call = |method: &str, params: serde_json::Value| host.call(method, &params);
    assert!(call("status", serde_json::json!({})).is_ok());
    assert_eq!(
        call(
            "configure",
            serde_json::json!({"apiBase": "https://api.puppyone.ai/api/v1"})
        ),
        Ok(serde_json::Value::Null)
    );
    assert!(call("status", serde_json::json!({})).unwrap()["deployment"].is_null());
    for method in [
        "identityRegister",
        "registryRegister",
        "connect",
        "stopSharing",
    ] {
        assert_eq!(
            call(method, serde_json::json!({})),
            Err(super::super::service::SHARING_UNAVAILABLE.to_owned()),
            "{method}"
        );
    }
    assert!(call("setPaused", serde_json::json!({"paused": true})).is_ok());
    assert!(call("execStopAll", serde_json::json!({})).is_ok());
    assert_eq!(
        call("modelConnectionsChanged", serde_json::json!({})),
        Ok(serde_json::json!(true))
    );
    host.start();
    assert_eq!(
        call("status", serde_json::json!({})).unwrap()["state"],
        "off"
    );
    host.dispose();
}

/// A second Host for the same App leaves the one already serving alone.
#[test]
fn a_second_server_leaves_the_serving_one_alone() {
    let temp = tempfile::tempdir().unwrap();
    let dir = state_dir(temp.path());
    let host = ServerService::new(dir.clone(), vec![], "0.4.0", None, memory_keys(), None);
    let runtime = super::super::remote::runtime();
    let (stop, _stopped) = tokio::sync::mpsc::unbounded_channel();
    runtime.spawn(control::serve(dir.clone(), host, stop));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (socket_path, token_path) = control::paths(&dir);
    while !socket_path.exists() || !token_path.exists() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let token = std::fs::read_to_string(control::paths(&dir).1).unwrap();
    // Exercise the existing-peer probe with a valid personal profile.
    // A headless profile with no Files module is rejected before it can probe.
    let second = ServerProcessOptions {
        modules: ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            ..Default::default()
        },
        agent_authority: super::super::access::AgentAuthority::PersonalOwner,
        gated: true,
        keys: memory_keys(),
        ..ServerProcessOptions::default()
    };
    assert_eq!(run_server(temp.path(), "0.4.0", second), 0);
    // The serving host kept its token: nothing replaced it.
    assert_eq!(
        std::fs::read_to_string(control::paths(&dir).1).unwrap(),
        token
    );
}

#[test]
fn concurrent_host_launch_elects_one_owner_until_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let first = claim_server(root.path()).unwrap().unwrap();
    assert!(claim_server(root.path()).unwrap().is_none());
    let dir = state_dir(root.path());
    let reporter = claim_reporter(&dir).unwrap().unwrap();
    assert!(claim_reporter(&dir).unwrap().is_none());
    // Simulate a concurrent fork holding a duplicate until exec. A drop
    // that relies only on closing the original would keep the role busy.
    #[cfg(unix)]
    let _inherited_reporter = reporter.0.try_clone().unwrap();
    #[cfg(unix)]
    let _inherited_host = first.0.try_clone().unwrap();
    drop(reporter);
    assert!(claim_reporter(&dir).unwrap().is_some());
    let other = tempfile::tempdir().unwrap();
    assert!(claim_server(other.path()).unwrap().is_some());
    drop(first);
    assert!(claim_server(root.path()).unwrap().is_some());
}

#[test]
fn a_profile_switch_cannot_launch_two_engines_for_one_identity() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join("previous");
    let current = root.path().join("current");
    let first = claim_profile(&legacy, root.path()).unwrap().unwrap();
    assert!(claim_profile(&current, root.path()).unwrap().is_none());
    // An older launcher still contends on the actual data root.
    assert!(claim_server(&legacy).unwrap().is_none());
    drop(first);
    assert!(claim_profile(&current, root.path()).unwrap().is_some());
}

#[test]
fn a_headless_profile_without_files_fails_before_opening_control() {
    let temp = tempfile::tempdir().unwrap();
    let options = ServerProcessOptions {
        modules: ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            ..Default::default()
        },
        gated: false,
        keys: memory_keys(),
        ..Default::default()
    };
    assert_eq!(run_server(temp.path(), "0.4.0", options), 2);
    let (socket, token) = control::paths(&state_dir(temp.path()));
    assert!(!socket.exists() && !token.exists());
}
