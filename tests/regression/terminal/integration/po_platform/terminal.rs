use super::*;
/// Input and resizes reach the session in the order they were made; a
/// paste over 1 MiB is refused before anything is sent, and input a
/// session cannot take fails visibly rather than being kept to replay.
#[test]
fn input_keeps_its_order_and_what_cannot_be_delivered_fails_visibly() {
    crate::localization::set_current("en");
    let (terminal, bridge) = Terminal::bridged(Wake::default());
    terminal.input(b"a".to_vec()).unwrap();
    terminal.resize(24, 80);
    terminal.resize(24, 120);
    terminal.input(b"b".to_vec()).unwrap();
    let sent: Vec<_> = bridge.requests.try_iter().collect();
    assert!(matches!(
        sent.as_slice(),
        [
            Request::Input(a),
            Request::Resize(24, 80),
            Request::Resize(24, 120),
            Request::Input(b),
        ] if a == b"a" && b == b"b"
    ));
    let refused = terminal.input(vec![b'x'; 1024 * 1024 + 1]).unwrap_err();
    assert_eq!(
        refused,
        crate::localization::t("native.terminal.pasteTooLarge")
    );
    assert!(bridge.requests.try_recv().is_err());
    // Gone: the input fails, and nothing waits to be sent again.
    drop(bridge);
    assert!(terminal.input(b"later".to_vec()).is_err());
}
/// Output waits in a bounded queue for the screen: a noisy process
/// that its screen does not read stops at its writes instead of
/// filling memory, reading again lets it finish, and closing the
/// session ends one that is still waiting.
#[cfg(unix)]
#[test]
fn a_noisy_process_waits_for_its_screen_and_closing_ends_it() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let noisy = |name: &str| {
        let marker = dir.path().join(name);
        let terminal = Terminal::spawn_command(
            dir.path().into(),
            Some(LaunchCommand {
                executable: "/bin/sh".into(),
                arguments: vec![
                    "-c".into(),
                    "head -c 8000000 /dev/zero | tr '\\0' x; : > \"$1\"".into(),
                    "fixture".into(),
                    marker.to_string_lossy().into(),
                ],
                environment: vec![],
            }),
            "shell",
            Wake::default(),
            format!("noisy-{name}-{}", uuid::Uuid::new_v4()),
        );
        (terminal, marker)
    };
    let (read, read_marker) = noisy("read");
    let (closed, closed_marker) = noisy("closed");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        !read_marker.exists() && !closed_marker.exists(),
        "a process ran ahead of its screen"
    );
    let pid = closed.pid.load(Ordering::Acquire);
    assert!(pid > 0 && unsafe { libc::kill(pid, 0) } == 0);
    drop(closed);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "a waiting process survived its close"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut bytes = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match read
            .events
            .recv_timeout(remaining)
            .expect("the read process did not finish")
        {
            Event::Started { .. } => (),
            Event::Data(data) => bytes += data.len(),
            Event::Error(error) => panic!("{error}"),
            Event::Exit(code) => {
                assert_eq!(code, 0);
                break;
            }
        }
    }
    assert!(bytes >= 8_000_000, "{bytes}");
    assert!(read_marker.exists());
    assert!(!closed_marker.exists());
}
/// Sessions started together each run in their own folder at their own
/// size, sharing nothing but the folder they were given.
#[cfg(unix)]
#[test]
fn sessions_started_together_run_in_their_folder_at_their_size() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let shared = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let sessions: Vec<_> = [
        (shared.path(), 24, 80),
        (shared.path(), 25, 81),
        (other.path(), 26, 82),
    ]
    .into_iter()
    .map(|(root, rows, cols)| {
        let terminal = Terminal::spawn(
            root.into(),
            Some(PathBuf::from("/bin/sh")),
            "shell",
            Wake::default(),
            format!("together-{}", uuid::Uuid::new_v4()),
        );
        terminal.resize(rows, cols);
        terminal
            .input(b"pwd -P; stty size; exit\n".to_vec())
            .unwrap();
        (
            terminal,
            crate::platform::paths::canonical_user_path(root).unwrap(),
            format!("{rows} {cols}"),
        )
    })
    .collect();
    for (terminal, folder, size) in &sessions {
        let mut output = String::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match terminal
                .events
                .recv_timeout(remaining)
                .expect("the session did not finish")
            {
                Event::Started { .. } => (),
                Event::Data(bytes) => output.push_str(&String::from_utf8_lossy(&bytes)),
                Event::Error(error) => panic!("{error}"),
                Event::Exit(_) => break,
            }
        }
        let lines: Vec<&str> = output
            .lines()
            .map(|l| l.trim().trim_start_matches("$ ").trim())
            .collect();
        assert!(
            lines.contains(&folder.to_string_lossy().as_ref()),
            "{output}"
        );
        assert!(lines.contains(&size.as_str()), "{output}");
    }
}
/// `queues early input until the session connection is ready without
/// retrying it`: what is typed while the session is still being
/// prepared waits for its process, which reads it exactly once.
#[cfg(unix)]
#[test]
fn input_typed_before_the_process_starts_reaches_it_once() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let (release, gate) = mpsc::channel::<()>();
    let terminal = Terminal::spawn_prepared(
        dir.path().into(),
        "shell",
        Wake::default(),
        format!("early-input-{}", uuid::Uuid::new_v4()),
        move || {
            gate.recv().unwrap();
            Ok(Some(LaunchCommand {
                executable: "/bin/sh".into(),
                arguments: vec![
                    "-c".into(),
                    "read first; read second; printf '<%s|%s>\\n' \"$first\" \"$second\"".into(),
                ],
                environment: vec![],
            }))
        },
    );
    terminal.input(b"early\n".to_vec()).unwrap();
    release.send(()).unwrap();
    terminal.input(b"late\n".to_vec()).unwrap();
    let mut output = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match terminal
            .events
            .recv_timeout(remaining)
            .expect("the session did not finish")
        {
            Event::Started { .. } => (),
            Event::Data(bytes) => output.push_str(&String::from_utf8_lossy(&bytes)),
            Event::Error(error) => panic!("{error}"),
            Event::Exit(code) => {
                assert_eq!(code, 0);
                break;
            }
        }
    }
    // Read once each, in order: a replay would read `early` twice.
    assert!(output.contains("<early|late>"), "{output}");
}
#[test]
fn closing_a_terminal_during_preparation_releases_its_lease_without_starting_the_late_command() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("must-not-start");
    let command_marker = marker.clone();
    let owner = format!("prepare-close-{}", uuid::Uuid::new_v4());
    let (entered, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let terminal = Terminal::spawn_prepared(
        dir.path().into(),
        "shell",
        Wake::default(),
        owner.clone(),
        move || {
            entered.send(()).unwrap();
            gate.recv().unwrap();
            Ok(Some(LaunchCommand {
                executable: "/bin/sh".into(),
                arguments: vec![
                    "-c".into(),
                    ": > \"$1\"".into(),
                    "fixture".into(),
                    command_marker.to_string_lossy().into(),
                ],
                environment: vec![],
            }))
        },
    );
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        super::super::host_budget::Budget::global()
            .snapshot()
            .iter()
            .any(|r| r.owner == owner)
    );
    drop(terminal);
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while super::super::host_budget::Budget::global()
        .snapshot()
        .iter()
        .any(|r| r.owner == owner)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "preparation retained the process lease"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        !marker.exists(),
        "a late resolution started a command after its terminal closed"
    );
}
#[cfg(unix)]
#[test]
fn verified_cli_arguments_and_environment_reach_the_real_pty_without_shell_interpolation() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let terminal = Terminal::spawn_command(
            dir.path().into(),
            Some(LaunchCommand {
                executable: "/bin/sh".into(),
                arguments: vec![
                    "-c".into(),
                    "printf 'ARG=<%s> ENV=<%s> TERM=<%s>\\n' \"$1\" \"$PUPPYONE_RECIPE_TEST\" \"$TERM\"".into(),
                    "fixture".into(),
                    "literal $(touch must-not-exist)".into(),
                ],
                environment: vec![("PUPPYONE_RECIPE_TEST".into(), "private value".into()), ("TERM".into(), "dumb".into())],
            }),
            "shell",
            Wake::default(),
            format!("recipe-test-{}", uuid::Uuid::new_v4()),
        );
    let mut output = String::new();
    let mut exited = false;
    let expected =
        "ARG=<literal $(touch must-not-exist)> ENV=<private value> TERM=<xterm-256color>";
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !exited || !output.contains("ARG=<") {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match terminal
            .events
            .recv_timeout(remaining)
            .expect("PTY recipe did not finish")
        {
            Event::Started { .. } => (),
            Event::Data(bytes) => output.push_str(&String::from_utf8_lossy(&bytes)),
            Event::Error(error) => panic!("{error}"),
            Event::Exit(code) => {
                assert_eq!(code, 0);
                exited = true;
            }
        }
    }
    assert!(output.contains(expected), "{output}");
    assert!(!dir.path().join("must-not-exist").exists());
}
