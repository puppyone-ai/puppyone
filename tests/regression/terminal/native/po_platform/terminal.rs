use super::*;

#[test]
fn real_pty_input_resize_and_cleanup() {
    let _exclusive = PTY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let terminal = Terminal::spawn(
        dir.path().into(),
        Some(PathBuf::from("/bin/sh")),
        "shell",
        Wake::default(),
        "test".into(),
    );
    terminal.resize(33, 91);
    terminal
        .input(b"printf 'GPUI_PTY_OK\\n'; stty size\n".to_vec())
        .unwrap();
    let start = std::time::Instant::now();
    let mut output = String::new();
    while !output.contains("33 91") {
        match terminal
            .events
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
        {
            Event::Started { .. } => (),
            Event::Data(bytes) => output.push_str(&String::from_utf8_lossy(&bytes)),
            Event::Error(e) => panic!("{e}"),
            Event::Exit(code) => panic!("early exit {code}"),
        }
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    assert!(output.contains("GPUI_PTY_OK"));
    let pid = terminal.pid.load(Ordering::Acquire);
    assert!(pid > 0);
    drop(terminal);
    let start = std::time::Instant::now();
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "PTY process survived close"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
