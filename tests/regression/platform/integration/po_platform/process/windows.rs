use super::*;

#[test]
fn foreground_child_pid_detects_live_child_and_clears_after_exit() {
    let mut parent = Command::new("cmd.exe");
    hide_console_std(&mut parent);
    parent.args(["/C", "ping -n 6 127.0.0.1 >nul"]);
    let mut child = parent.spawn().expect("spawn cmd.exe");
    let parent_pid = child.id();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut detected = false;
    while std::time::Instant::now() < deadline {
        let fg = foreground_child_pid(parent_pid);
        if fg > 0 && fg != parent_pid as i32 {
            detected = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(
        detected,
        "expected foreground_child_pid to detect ping.exe child of cmd.exe ({parent_pid})"
    );

    terminate_descendants(parent_pid);
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(foreground_child_pid(parent_pid), parent_pid as i32);
}
