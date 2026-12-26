//! macOS desktop shell adapter (`/usr/bin/open` + AppKit About panel).
use std::{ffi::OsStr, path::Path, process::Stdio};

fn spawn(args: &[&OsStr]) -> Result<(), String> {
    crate::platform::process::command("/usr/bin/open")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(super) fn reveal(path: &Path) -> Result<(), String> {
    spawn(&["-R".as_ref(), path.as_os_str()])
}

pub(super) fn open_directory(path: &Path) -> Result<(), String> {
    spawn(&[path.as_os_str()])
}

pub(super) fn open_file(path: &Path) -> Result<(), String> {
    spawn(&[path.as_os_str()])
}

pub(super) fn open_url(url: &str) -> Result<(), String> {
    spawn(&[url.as_ref()])
}

pub(super) fn show_about_panel() {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        objc2_app_kit::NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanel(None);
    }
}

#[allow(dead_code)]
pub(super) fn send_notification(title: &str, body: &str) {
    // Pass title/body strictly through argv (`on run argv`) so untrusted text
    // can never be evaluated as AppleScript code.
    let _ = crate::platform::process::command("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run",
            "--",
            title,
            body,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub(super) fn confirm_computer_command(details: &str) -> bool {
    // Fixed script. Treat names and command arguments strictly as data.
    const PROMPT: &str = r#"on run argv
        set response to display dialog (item 1 of argv) with title "PuppyOne Computer" buttons {"Cancel", "Run Once"} default button "Cancel" cancel button "Cancel" with icon caution giving up after 90
        if (gave up of response) or (button returned of response is not "Run Once") then error number -128
    end run"#;
    crate::platform::process::command("/usr/bin/osascript")
        .args(["-e", PROMPT, "--", details])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
