//! `platform/common/bounded-process-probe.mjs`: one short-lived child with
//! bounded output, a hard deadline and cancellation. Runtime probes and
//! platform environment acquisition share these budgets.
use super::command_environment::EnvMap;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::tooling::discovery::windows::process_invocation::resolve_process_invocation;
use crate::platform::paths::flavor::{posix_is_absolute, win32_is_absolute};
use crate::text;
use futures_util::future::LocalBoxFuture;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Semaphore;

// Shared by all providers and runtime hosts in this process. Queue time
// consumes the caller's existing deadline, so stale work cannot pile up.
static PROBE_SLOTS: Semaphore = Semaphore::const_new(8);

/// `runBoundedProcessProbe(file, args, options)` options.
#[derive(Clone)]
pub struct ProbeOptions {
    /// `None` inherits the host environment.
    pub env: Option<EnvMap>,
    pub cwd: Option<PathBuf>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub signal: Option<CancelSignal>,
    pub label: String,
    pub platform: String,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            env: None,
            cwd: None,
            timeout_ms: 1_500,
            max_output_bytes: 16 * 1024,
            signal: None,
            label: "Desktop process probe".into(),
            platform: node_platform().into(),
        }
    }
}

/// `{ stdout, stderr, code, signal }`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbeResult {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    pub signal: Option<String>,
}

/// An injectable probe (`runProbe`).
pub type ProbeRunner = Rc<
    dyn Fn(String, Vec<String>, ProbeOptions) -> LocalBoxFuture<'static, AgentResult<ProbeResult>>,
>;

/// The default runner.
pub fn default_probe_runner() -> ProbeRunner {
    Rc::new(|file, args, options| {
        Box::pin(async move { run_bounded_process_probe(&file, &args, options).await })
    })
}

/// `process.platform`.
pub fn node_platform() -> &'static str {
    crate::platform::process::node_platform()
}

fn validate_launch(executable_path: &str, args: &[String]) -> AgentResult<()> {
    let unsafe_text = |value: &str| value.contains(['\r', '\n', '\0']);
    if !(posix_is_absolute(executable_path) || win32_is_absolute(executable_path))
        || unsafe_text(executable_path)
    {
        return Err(
            AgentError::new("Local Agent probes require a safe absolute executable path.")
                .with_name("TypeError"),
        );
    }
    if args.len() > 16
        || args
            .iter()
            .any(|arg| text::len16(arg) > 4_096 || unsafe_text(arg))
    {
        return Err(
            AgentError::new("Local Agent probe arguments are invalid.").with_name("TypeError")
        );
    }
    Ok(())
}

async fn read_bounded(
    mut reader: impl AsyncRead + Unpin,
    total: Arc<AtomicUsize>,
    limit: usize,
) -> Result<Vec<u8>, ()> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => return Ok(bytes),
            Ok(count) => {
                if total.fetch_add(count, Ordering::Relaxed) + count > limit {
                    return Err(());
                }
                bytes.extend_from_slice(&buffer[..count]);
            }
        }
    }
}

/// `runBoundedProcessProbe(executablePath, args, options)`.
pub async fn run_bounded_process_probe(
    executable_path: &str,
    args: &[String],
    options: ProbeOptions,
) -> AgentResult<ProbeResult> {
    run_with_slots(executable_path, args, options, &PROBE_SLOTS).await
}

async fn run_with_slots(
    executable_path: &str,
    args: &[String],
    options: ProbeOptions,
    slots: &Semaphore,
) -> AgentResult<ProbeResult> {
    validate_launch(executable_path, args)?;
    let label = options.label.clone();
    let failure = |reason: &str| AgentError::new(format!("{label} {reason}"));
    let deadline =
        tokio::time::Instant::now() + Duration::from_millis(options.timeout_ms.clamp(1, 10_000));
    let cancelled = async {
        match options.signal.as_ref() {
            Some(signal) => {
                signal.cancelled().await;
            }
            None => futures_util::future::pending::<()>().await,
        }
    };
    tokio::pin!(cancelled);
    let _slot = tokio::select! {
        biased;
        _ = &mut cancelled => return Err(failure("was cancelled.")),
        _ = tokio::time::sleep_until(deadline) => return Err(failure("timed out.")),
        slot = slots.acquire() => slot.expect("probe semaphore is never closed"),
    };
    let inherited: EnvMap;
    let env = match options.env.as_ref() {
        Some(env) => env,
        None => {
            inherited = std::env::vars().collect();
            &inherited
        }
    };
    let invocation = resolve_process_invocation(executable_path, args, &options.platform, env)
        .map_err(|_| failure("could not start."))?;
    let mut command = crate::platform::process::tokio_command(&invocation.file);
    crate::platform::process::apply_tokio_args(
        &mut command,
        &invocation.args,
        invocation.verbatim_arguments,
    );
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(cwd) = options.cwd.as_ref() {
        command.current_dir(cwd);
    }
    if let Some(env) = options.env.as_ref() {
        command.env_clear().envs(env);
    }
    if tokio::time::Instant::now() >= deadline {
        return Err(failure("timed out."));
    }
    let (mut child, group) = crate::platform::process::spawn_probe(&mut command)
        .await
        .map_err(|error| {
            #[cfg(test)]
            if std::env::var_os("PUPPYONE_TEST_PROBE_DIAGNOSTICS").is_some() {
                eprintln!("probe spawn: {executable_path} {error:?}");
            }
            let _ = error;
            failure("could not start.")
        })?;
    let total = Arc::new(AtomicUsize::new(0));
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let limit = options.max_output_bytes;
    // Drain both pipes while the wrapper runs. Descendants can inherit the
    // writers, so waiting for EOF before reaping the wrapper can deadlock.
    let drain = async {
        tokio::try_join!(
            read_bounded(stdout, total.clone(), limit),
            read_bounded(stderr, total.clone(), limit)
        )
        .map_err(|_| failure("output exceeded the safety limit."))
    };
    let wait = async {
        let status = child.wait().await;
        // Close the process group on wrapper exit, then finish draining the
        // buffered output. Cancelling either future also drops this guard.
        drop(group);
        status.map_err(|_| failure("could not wait."))
    };
    let collect = async { tokio::try_join!(drain, wait) };
    let outcome = tokio::select! {
        biased;
        _ = cancelled => Err(failure("was cancelled.")),
        _ = tokio::time::sleep_until(deadline) => Err(failure("timed out.")),
        result = collect => result,
    };
    let ((stdout, stderr), status) = match outcome {
        Ok(output) => output,
        Err(error) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(error);
        }
    };
    let signal = crate::platform::process::exit_signal_name(&status);
    let result = ProbeResult {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        code: status.code(),
        signal,
    };
    #[cfg(test)]
    if std::env::var_os("PUPPYONE_TEST_PROBE_DIAGNOSTICS").is_some() {
        eprintln!("bounded probe {executable_path}: {result:?}");
    }
    Ok(result)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_agent/tooling/discovery/bounded_process_probe.rs"]
mod integration_tests;
