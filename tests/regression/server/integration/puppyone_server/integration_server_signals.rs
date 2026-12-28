//! The Server is born with whatever signal mask its launcher had. The desktop
//! app used to start it from a GCD worker thread, which blocks SIGCHLD and
//! SIGTERM, so the Server never heard its Agents exit and ignored a stop. Its
//! entry point clears that mask first; this starts the real `puppyone-server`
//! binary the old way (plain `Command`, every signal blocked) and asks it to
//! stop the ways the operating system does.
//!
//! A stop request quits the Server the way a `shutdown` over its control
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

/// Starts the Server for `data_dir` from a thread that blocks every signal.
fn start_blocked_server(data_dir: &std::path::Path) -> Child {
    let launch_dir = data_dir.to_path_buf();
    let mut server = std::thread::spawn(move || {
        po_platform::platform::process::block_all_signals();
        assert!(po_platform::platform::process::blocked_signals().contains(&SIGTERM));
        Command::new(env!("CARGO_BIN_EXE_puppyone-server"))
            .arg("--headless")
            .arg("--data-dir")
            .arg(&launch_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the Server starts")
    })
    .join()
    .unwrap();

    // Up and serving: it wrote its local socket token.
    let (_, token) = po_transport::agent_session::local_socket_paths(data_dir);
    let up = wait_for("the Server to serve", Duration::from_secs(30), || {
        token.exists() || server.try_wait().ok().flatten().is_some()
    });
    assert!(up && token.exists(), "the Server never came up: {:?}", server.try_wait());
    server
}

#[test]
fn a_server_launched_with_every_signal_blocked_still_stops_when_asked() {
    for signal in ["TERM", "INT", "HUP"] {
        let temp = tempfile::tempdir().unwrap();
        let data_dir = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
        let mut server = start_blocked_server(&data_dir);
        let (control_socket, control_token) = po_transport::control::paths(
            &po_server_runtime::process::state_dir(&data_dir),
        );
        assert!(
            wait_for("the control socket", Duration::from_secs(30), || control_token
                .exists()),
            "SIG{signal}: the control socket never came up"
        );

        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &server.id().to_string()])
            .status()
            .expect("kill runs");
        assert!(sent.success());
        let mut status = None;
        let exited = wait_for("the Server to stop", Duration::from_secs(15), || {
            status = server.try_wait().ok().flatten();
            status.is_some()
        });
        if !exited {
            let _ = server.kill();
            let _ = server.wait();
            panic!("a Server born with every signal blocked ignored SIG{signal}");
        }
        // It shut itself down rather than being killed by the signal.
        assert_eq!(status.unwrap().code(), Some(0), "SIG{signal}: {status:?}");
        assert!(
            !control_socket.exists() && !control_token.exists(),
            "SIG{signal}: the Server left its control socket behind"
        );
    }
}

/// Real launcher, two UI profiles under an isolated OS user. The loser
/// must leave the original engine and control token intact.
#[test]
fn desktop_profiles_share_one_server_but_an_isolated_fixture_does_not() {
    use po_transport::control;
    use po_server_runtime::process::state_dir;
    struct Running(Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    // HOME itself must fit the Unix socket fallback under ~/.puppyone-server.
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let home = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/PuppyOne GPUI")
    } else {
        home.join("puppyone-gpui")
    };
    let launch = |profile: &str, isolated: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_puppyone-server"));
        cmd.env("HOME", &home)
            .env("XDG_DATA_HOME", &home)
            .env("PUPPYONE_RUST_DATA_DIR", home.join(profile))
            .env_remove("PUPPYONE_HOST_DATA_DIR")
            .env_remove("PUPPYONE_HOST_DEPLOYMENT")
            .env_remove("PUPPYONE_LAB")
            .env_remove("PUPPYONE_SCREENSHOT")
            .env("PUPPYONE_ISOLATED_HOST", if isolated { "1" } else { "0" });
        Running(cmd.spawn().unwrap())
    };
    let mut first = launch("stable-ui", false);
    let token = control::paths(&state_dir(&root)).1;
    assert!(wait_for("shared Server", Duration::from_secs(20), || token.exists()));
    let before = std::fs::read(&token).unwrap();
    let mut dev = launch("dev-ui", false);
    assert!(wait_for("second launcher", Duration::from_secs(10), || {
        dev.0.try_wait().unwrap().is_some_and(|s| s.success())
    }));
    assert!(first.0.try_wait().unwrap().is_none());
    assert_eq!(std::fs::read(&token).unwrap(), before);
    assert!(!state_dir(&home.join("dev-ui")).exists());
    assert!(!state_dir(&home.join("stable-ui")).exists());
    let _fixture = launch("fixture", true);
    let fixture = control::paths(&state_dir(&home.join("fixture"))).1;
    assert!(wait_for("isolated Server", Duration::from_secs(20), || {
        fixture.exists()
    }));
    assert_ne!(std::fs::read(fixture).unwrap(), before);
}
