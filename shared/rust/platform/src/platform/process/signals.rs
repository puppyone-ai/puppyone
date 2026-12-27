//! The signal state every process PuppyOne starts is born with.
//!
//! On macOS, GPUI runs background work on GCD worker threads, and those
//! threads block nearly every asynchronous signal (SIGCHLD, SIGTERM, SIGINT,
//! SIGHUP, ...). Rust's `Command` hands the spawning thread's signal mask to
//! the child unchanged, so a Server started from such a thread, and every Agent
//! that Server starts, never hears SIGCHLD or SIGTERM: an async runtime (tokio)
//! misses its children's exits and waits until some timeout, and a stop
//! request is ignored. Node/libuv and portable-pty clear the mask for their
//! children; so does every process built in this module.

/// Clears the calling thread's signal mask. Threads inherit the mask of the
/// thread that creates them, so an entry point calls this before it starts
/// any thread: the whole process can then be notified of child exits and
/// asked to stop, whoever launched it.
pub fn reset_signal_mask() {
    #[cfg(unix)]
    // SAFETY: `sigemptyset` initialises the set before `pthread_sigmask`
    // reads it; both only touch the calling thread.
    unsafe {
        let mut empty: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut empty);
        libc::pthread_sigmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
    }
}

/// Resolves once the operating system asks this process to stop: SIGTERM
/// (`kill`, launchd at logout), SIGINT (Ctrl-C) or SIGHUP on Unix; Ctrl-C,
/// Ctrl-Break, closing the console or shutting down on Windows. A service
/// awaits it beside its own stop request so it quits the same way both
/// times: the processes it started are stopped, not left running without
/// it. Awaiting it replaces those signals' default action for the rest of
/// the process's life, so only a process's entry point should.
pub async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{Signal, SignalKind, signal};
        async fn next(stream: &mut Option<Signal>) {
            match stream {
                Some(stream) => {
                    stream.recv().await;
                }
                None => std::future::pending().await,
            }
        }
        let mut terminate = signal(SignalKind::terminate()).ok();
        let mut interrupt = signal(SignalKind::interrupt()).ok();
        let mut hangup = signal(SignalKind::hangup()).ok();
        tokio::select! {
            _ = next(&mut terminate) => {}
            _ = next(&mut interrupt) => {}
            _ = next(&mut hangup) => {}
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
        macro_rules! next {
            ($listen:expr) => {
                async {
                    match $listen {
                        Ok(mut stream) => {
                            stream.recv().await;
                        }
                        Err(_) => std::future::pending::<()>().await,
                    }
                }
            };
        }
        tokio::select! {
            _ = next!(ctrl_c()) => {}
            _ = next!(ctrl_break()) => {}
            _ = next!(ctrl_close()) => {}
            _ = next!(ctrl_shutdown()) => {}
        }
    }
    #[cfg(not(any(unix, windows)))]
    std::future::pending::<()>().await
}

/// Makes `command`'s child start with an empty signal mask, whatever thread
/// spawns it.
pub(super) fn clean_child_std(command: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: runs between fork and exec; `sigemptyset` and
        // `sigprocmask` are async-signal-safe and allocate nothing.
        unsafe {
            command.pre_exec(clear_mask_in_child);
        }
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// [`clean_child_std`] for a `tokio::process::Command`.
pub(super) fn clean_child_tokio(command: &mut tokio::process::Command) {
    #[cfg(unix)]
    // SAFETY: as in `clean_child_std`.
    unsafe {
        command.pre_exec(clear_mask_in_child);
    }
    #[cfg(not(unix))]
    let _ = command;
}

#[cfg(unix)]
fn clear_mask_in_child() -> std::io::Result<()> {
    // SAFETY: async-signal-safe calls on a set this function owns.
    unsafe {
        let mut empty: libc::sigset_t = std::mem::zeroed();
        if libc::sigemptyset(&mut empty) != 0
            || libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut()) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Signals the calling thread currently blocks (test support).
#[cfg(all(unix, any(test, feature = "test-support")))]
pub fn blocked_signals() -> Vec<i32> {
    // SAFETY: reads the calling thread's mask into a set this function owns.
    unsafe {
        let mut current: libc::sigset_t = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_SETMASK, std::ptr::null(), &mut current);
        (1..32)
            .filter(|signal| libc::sigismember(&current, *signal) == 1)
            .collect()
    }
}

/// Blocks every signal on the calling thread, as a GCD worker thread does
/// (test support).
#[cfg(all(unix, any(test, feature = "test-support")))]
pub fn block_all_signals() {
    // SAFETY: fills a set this function owns, then applies it to the calling thread.
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut all);
        libc::pthread_sigmask(libc::SIG_BLOCK, &all, std::ptr::null_mut());
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/process/signals_tests.rs"]
mod integration_tests;
