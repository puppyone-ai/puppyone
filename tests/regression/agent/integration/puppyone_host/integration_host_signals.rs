//! The Host is born with whatever signal mask its launcher had. The desktop
//! app used to start it from a GCD worker thread, which blocks SIGCHLD and
//! SIGTERM, so the Host never heard its Agents exit and ignored a stop. Its
//! entry point clears that mask first; this starts the real `puppyone-host`
//! binary the old way (plain `Command`, every signal blocked) and asks it to
//! stop the ways the operating system does.
//!
//! A stop request quits the Host the way a `shutdown` over its control
//! socket does: it exits on its own (code 0) after stopping what it started
//! and removing its control socket, instead of dying at once and leaving its
//! Agent processes running without it.
#![cfg(unix)]

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SIGTERM: i32 = 15;

fn wait_for(what: &str, limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !done() {
        if Instant::now() > deadline {
            eprintln!("timed out waiting for {what}");
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    true
}

/// Starts the Host for `data_dir` from a thread that blocks every signal.
fn start_blocked_host(data_dir: &std::path::Path) -> Child {
    let launch_dir = data_dir.to_path_buf();
    let mut host = std::thread::spawn(move || {
        po_platform::platform::process::block_all_signals();
        assert!(po_platform::platform::process::blocked_signals().contains(&SIGTERM));
        Command::new(env!("CARGO_BIN_EXE_puppyone-host"))
            .arg("--headless")
            .arg("--data-dir")
            .arg(&launch_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the Host starts")
    })
    .join()
    .unwrap();

    // Up and serving: it wrote its local socket token.
    let (_, token) = po_workspace::workspace::hosts::agent_session::local_socket_paths(data_dir);
    let up = wait_for("the Host to serve", Duration::from_secs(30), || {
        token.exists() || host.try_wait().ok().flatten().is_some()
    });
    assert!(up && token.exists(), "the Host never came up: {:?}", host.try_wait());
    host
}

#[test]
fn a_host_launched_with_every_signal_blocked_still_stops_when_asked() {
    for signal in ["TERM", "INT", "HUP"] {
        let temp = tempfile::tempdir().unwrap();
        let data_dir = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
        let mut host = start_blocked_host(&data_dir);
        let (control_socket, control_token) = po_workspace::workspace::hosts::control::paths(
            &po_workspace::workspace::hosts::process::state_dir(&data_dir),
        );
        assert!(
            wait_for("the control socket", Duration::from_secs(30), || control_token
                .exists()),
            "SIG{signal}: the control socket never came up"
        );

        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &host.id().to_string()])
            .status()
            .expect("kill runs");
        assert!(sent.success());
        let mut status = None;
        let exited = wait_for("the Host to stop", Duration::from_secs(15), || {
            status = host.try_wait().ok().flatten();
            status.is_some()
        });
        if !exited {
            let _ = host.kill();
            let _ = host.wait();
            panic!("a Host born with every signal blocked ignored SIG{signal}");
        }
        // It shut itself down rather than being killed by the signal.
        assert_eq!(status.unwrap().code(), Some(0), "SIG{signal}: {status:?}");
        assert!(
            !control_socket.exists() && !control_token.exists(),
            "SIG{signal}: the Host left its control socket behind"
        );
    }
}
