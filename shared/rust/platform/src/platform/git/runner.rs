//! Native counterpart of `electron/local-api/git/runner.mjs`. Command owners
//! choose read/mutation/network/clone budgets and only reads suppress optional
//! index refresh locks. Child-specific environment never leaks to other tasks.
use crate::platform::process::{self, OutputLimits, OutputOptions};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

pub const MAX_BUFFER: usize = 4 * 1024 * 1024;
pub(super) const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Mutation,
    Network,
    Clone,
}
impl Kind {
    fn timeout(self) -> Duration {
        Duration::from_secs(match self {
            Self::Read => 5,
            Self::Mutation => 120,
            Self::Network => 60,
            Self::Clone => 600,
        })
    }
}

/// Platform-appropriate `git` executable path.
pub fn git_executable() -> &'static Path {
    #[cfg(windows)]
    {
        Path::new("git")
    }
    #[cfg(not(windows))]
    {
        Path::new("/usr/bin/git")
    }
}

/// Builds a `git` command pre-configured to suppress console window flashes on Windows.
pub fn command() -> std::process::Command {
    let mut cmd = crate::platform::process::command(git_executable());
    process::hide_console_std(&mut cmd);
    cmd
}

pub(super) fn execute(
    root: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    cancel: &AtomicBool,
    kind: Kind,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let args = arguments(args);
    execute_prepared(
        root,
        Invocation {
            program: git_executable(),
            args: &args,
            environment: &[],
        },
        input,
        cancel,
        kind,
        max_bytes,
    )
}

/// Git options belong inside any OS sandbox wrapper, before the subcommand.
/// Paths remain literal even when a filename contains Git pathspec syntax.
pub fn arguments<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec![
        "--literal-pathspecs",
        "-c",
        "color.ui=false",
        "-c",
        "core.quotepath=false",
        "-c",
        "core.pager=cat",
    ];
    all.extend(args);
    all
}

/// A command already wrapped by the owner's execution policy. The wrapper's
/// argv and environment are preserved; it cannot bypass the Git I/O budget.
pub struct Invocation<'a> {
    pub program: &'a Path,
    pub args: &'a [&'a str],
    pub environment: &'a [(&'a str, &'a str)],
}
pub fn execute_prepared(
    root: &Path,
    invocation: Invocation<'_>,
    input: Option<&[u8]>,
    cancel: &AtomicBool,
    kind: Kind,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut environment = invocation.environment.to_vec();
    environment.extend([("LANG", "C"), ("GCM_INTERACTIVE", "never")]);
    if kind == Kind::Read {
        environment.push(("GIT_OPTIONAL_LOCKS", "0"));
    }
    process::run_output_with(
        invocation.program,
        invocation.args,
        root,
        input,
        kind.timeout(),
        cancel,
        OutputOptions {
            limits: OutputLimits {
                stdout: max_bytes,
                stderr: MAX_BUFFER,
            },
            environment: &environment,
        },
    )
    .map(|result| result.stdout)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/source-control/integration/po_platform/git/runner.rs"]
mod integration_tests;
