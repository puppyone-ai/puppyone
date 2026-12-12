//! The Host is born with whatever signal mask its launcher had. The desktop
//! app used to start it from a GCD worker thread, which blocks SIGCHLD and
//! SIGTERM, so the Host never heard its Agents exit and ignored a stop. Its
//! entry point clears that mask first; this starts the real `puppyone-host`
//! binary the old way (plain `Command`, every signal blocked) and stops it
//! with SIGTERM.
#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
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

#[test]
fn a_host_launched_with_every_signal_blocked_still_stops_on_sigterm() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    let launch_dir = data_dir.clone();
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
    let (_, token) = po_workspace::workspace::hosts::agent_session::local_socket_paths(&data_dir);
    let up = wait_for("the Host to serve", Duration::from_secs(30), || {
        token.exists() || host.try_wait().ok().flatten().is_some()
    });
    assert!(up && token.exists(), "the Host never came up: {:?}", host.try_wait());

    let stopped = Command::new("kill")
        .args(["-TERM", &host.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    let mut status = None;
    let exited = wait_for("the Host to stop", Duration::from_secs(5), || {
        status = host.try_wait().ok().flatten();
        status.is_some()
    });
    if !exited {
        let _ = host.kill();
        let _ = host.wait();
        panic!("a Host born with SIGTERM blocked ignored the stop request");
    }
    assert_eq!(status.unwrap().signal(), Some(SIGTERM));
}
