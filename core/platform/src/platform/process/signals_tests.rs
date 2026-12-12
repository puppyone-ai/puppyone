//! Processes PuppyOne starts are born with an empty signal mask, whichever
//! thread starts them (GPUI's GCD workers block nearly every signal).
#![cfg(unix)]

use super::*;
use crate::platform::process::{command, python_command_for_test, tokio_command};
use std::time::{Duration, Instant};

/// Prints the child's own blocked signals, one number per line.
const PRINT_MASK: &str =
    "import signal\nfor s in sorted(signal.pthread_sigmask(signal.SIG_BLOCK, [])): print(int(s))";

fn python_program() -> std::ffi::OsString {
    python_command_for_test().get_program().to_owned()
}

/// Runs `body` on a fresh thread that first blocks every signal, as a GCD
/// worker thread does, so the test thread's own mask is never touched.
fn on_masked_thread<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        block_all_signals();
        assert!(
            blocked_signals().contains(&libc::SIGCHLD),
            "the test thread must start masked"
        );
        body()
    })
    .join()
    .expect("masked thread panicked")
}

fn parse_mask(stdout: &[u8]) -> Vec<i32> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[test]
fn a_plain_std_child_inherits_the_mask() {
    // The control: without the reset, the child is born deaf. If this ever
    // fails, the other tests in this file no longer prove anything.
    let program = python_program();
    let mask = on_masked_thread(move || {
        let output = std::process::Command::new(program)
            .args(["-c", PRINT_MASK])
            .output()
            .expect("python runs");
        parse_mask(&output.stdout)
    });
    assert!(mask.contains(&libc::SIGCHLD), "mask: {mask:?}");
    assert!(mask.contains(&libc::SIGTERM), "mask: {mask:?}");
}

#[test]
fn a_child_built_by_command_starts_with_no_blocked_signals() {
    let program = python_program();
    let mask = on_masked_thread(move || {
        let output = command(program)
            .args(["-c", PRINT_MASK])
            .output()
            .expect("python runs");
        assert!(output.status.success(), "{output:?}");
        parse_mask(&output.stdout)
    });
    assert_eq!(mask, Vec::<i32>::new());
}

#[test]
fn a_child_built_by_tokio_command_starts_with_no_blocked_signals() {
    let program = python_program();
    let mask = on_masked_thread(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let output = tokio_command(program)
                .args(["-c", PRINT_MASK])
                .output()
                .await
                .expect("python runs");
            assert!(output.status.success(), "{output:?}");
            parse_mask(&output.stdout)
        })
    });
    assert_eq!(mask, Vec::<i32>::new());
}

#[test]
fn a_child_started_from_a_masked_thread_stops_on_sigterm() {
    let mut child = on_masked_thread(|| {
        command("sleep")
            .arg("30")
            .stdin(std::process::Stdio::null())
            .spawn()
            .expect("sleep starts")
    });
    let pid = libc::pid_t::try_from(child.id()).expect("pid fits");
    // SAFETY: signals a child this test owns and has not reaped yet.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(libc::SIGTERM));
            return;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("a child born with SIGTERM blocked ignored the stop request");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn reset_signal_mask_clears_the_thread_and_the_threads_it_starts() {
    let (own, inherited) = on_masked_thread(|| {
        reset_signal_mask();
        let own = blocked_signals();
        let inherited = std::thread::spawn(blocked_signals)
            .join()
            .expect("child thread");
        (own, inherited)
    });
    assert_eq!(own, Vec::<i32>::new());
    assert_eq!(inherited, Vec::<i32>::new());
}
