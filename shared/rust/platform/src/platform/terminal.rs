pub mod colors;
pub mod environment;
pub mod shell;
// Real PTY cases share the application-wide concurrent-start budget.
#[cfg(test)]
static PTY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
use crate::wake::Wake;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::Duration,
};
/// Keep the synthetic VEOF for a PTY without stdin out of captured output.
/// Leave canonical mode intact so an application reading stdin sees EOF.
#[cfg(unix)]
pub fn suppress_pty_echo(master: &dyn portable_pty::MasterPty) -> std::io::Result<()> {
    let fd = master.as_raw_fd().ok_or(std::io::ErrorKind::Unsupported)?;
    let mut state = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: the borrowed master owns the descriptor throughout both calls.
    // tcgetattr initializes state on success and tcsetattr only reads it.
    unsafe {
        if libc::tcgetattr(fd, state.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut state = state.assume_init();
        state.c_lflag &= !libc::ECHO;
        if libc::tcsetattr(fd, libc::TCSANOW, &state) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

// ConPTY does not use a Unix terminal line discipline.
#[cfg(windows)]
pub fn suppress_pty_echo(_: &dyn portable_pty::MasterPty) -> std::io::Result<()> {
    Ok(())
}

/// A process recipe passed directly to the PTY. An Agent session builds an
/// interactive shell recipe from its verified executable and fixed arguments.
#[derive(Clone, Debug, Default)]
pub struct LaunchCommand {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
}
struct PreparedLaunch {
    command: Option<LaunchCommand>,
    bootstrap: Option<String>,
    replace_environment: bool,
}
pub enum Event {
    Started { input_shell: String },
    Data(Vec<u8>),
    Error(String),
    Exit(u32),
}
/// What a session is asked: keystrokes, and a new size (rows, columns).
pub enum Request {
    Input(Vec<u8>),
    Resize(u16, u16),
}
struct ChildGuard(Box<dyn portable_pty::Child + Send + Sync>);
impl std::ops::Deref for ChildGuard {
    type Target = Box<dyn portable_pty::Child + Send + Sync>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for ChildGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
pub struct Terminal {
    tx: SyncSender<Request>,
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    #[cfg_attr(not(unix), allow(dead_code))]
    pid: Arc<AtomicI32>,
    #[cfg_attr(not(unix), allow(dead_code))]
    foreground: Arc<AtomicI32>,
}
impl Terminal {
    /// A session with no PTY behind it (tests and lab fixtures).
    #[cfg(any(test, feature = "dev-capture", feature = "test-support"))]
    pub fn disconnected_for_test() -> Self {
        let (tx, _) = mpsc::sync_channel(1);
        let (_, events) = mpsc::sync_channel(1);
        Self {
            tx,
            events,
            stop: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(AtomicI32::new(0)),
            foreground: Arc::new(AtomicI32::new(0)),
        }
    }
    /// A session whose process runs elsewhere (another computer's folder):
    /// what it is asked arrives on the [`Bridge`], and what it says goes
    /// back through it. Dropping the session stops the bridge.
    pub fn bridged(wake: Wake) -> (Self, Bridge) {
        let (tx, requests) = mpsc::sync_channel(64);
        let (events, receiver) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let bridge = Bridge {
            requests,
            outlet: Outlet {
                events,
                wake,
                stop: stop.clone(),
            },
        };
        let terminal = Self {
            tx,
            events: receiver,
            stop,
            pid: Arc::new(AtomicI32::new(0)),
            foreground: Arc::new(AtomicI32::new(0)),
        };
        (terminal, bridge)
    }
    /// Starts a PTY host under the process budget of `owner` (its window).
    /// A refused reservation reports capacity instead of starting a shell.
    /// `launcher` is the terminal's launcher (`shell` or a local Agent id):
    /// with that Agent's Hook enabled the session reports file activity.
    pub fn spawn(
        root: PathBuf,
        executable: Option<PathBuf>,
        launcher: &'static str,
        wake: Wake,
        owner: String,
    ) -> Self {
        Self::spawn_command(
            root,
            executable.map(|executable| LaunchCommand {
                executable,
                ..Default::default()
            }),
            launcher,
            wake,
            owner,
        )
    }
    /// Launch a CLI recipe without dropping its prefix arguments or captured environment.
    pub fn spawn_command(
        root: PathBuf,
        launch: Option<LaunchCommand>,
        launcher: &'static str,
        wake: Wake,
        owner: String,
    ) -> Self {
        Self::spawn_prepared(root, launcher, wake, owner, move || Ok(launch))
    }
    /// Preparation is authoritative and completes before allocating a PTY or
    /// starting a process. Closing the view while it runs prevents late launch.
    pub fn spawn_prepared(
        root: PathBuf,
        launcher: &'static str,
        wake: Wake,
        owner: String,
        prepare: impl FnOnce() -> Result<Option<LaunchCommand>, String> + Send + 'static,
    ) -> Self {
        Self::spawn_with_bootstrap(root, launcher, wake, owner, move || {
            Ok(PreparedLaunch {
                command: prepare()?,
                bootstrap: None,
                replace_environment: false,
            })
        })
    }
    /// Starts an interactive shell whose first foreground command is the Agent.
    /// The preparation boundary still runs before PTY allocation and can fail closed.
    pub fn spawn_shell_prepared(
        root: PathBuf,
        launcher: &'static str,
        wake: Wake,
        owner: String,
        prepare: impl FnOnce() -> Result<shell::ShellHost, String> + Send + 'static,
    ) -> Self {
        Self::spawn_with_bootstrap(root, launcher, wake, owner, move || {
            let mut host = prepare()?;
            let mut host_environment = shell::Environment::new();
            if let Some(endpoint) = super::cli_control::serving() {
                host_environment.insert(
                    "PUPPYONE_CLI_ENDPOINT".into(),
                    endpoint.to_string_lossy().into_owned(),
                );
            }
            if let Some(bundle) = super::cli_control::bundle_path() {
                host_environment.insert(
                    "PUPPYONE_APP_PATH".into(),
                    bundle.to_string_lossy().into_owned(),
                );
            }
            host.prepare_environment(
                env!("CARGO_PKG_VERSION"),
                &host_environment,
                shell::current_platform(),
            );
            Ok(PreparedLaunch {
                command: Some(host.command),
                bootstrap: host.bootstrap_input,
                replace_environment: true,
            })
        })
    }
    fn spawn_with_bootstrap(
        root: PathBuf,
        launcher: &'static str,
        wake: Wake,
        owner: String,
        prepare: impl FnOnce() -> Result<PreparedLaunch, String> + Send + 'static,
    ) -> Self {
        Self::spawn_with_bootstrap_writer(root, launcher, wake, owner, prepare, write_bootstrap)
    }
    fn spawn_with_bootstrap_writer(
        root: PathBuf,
        launcher: &'static str,
        wake: Wake,
        owner: String,
        prepare: impl FnOnce() -> Result<PreparedLaunch, String> + Send + 'static,
        bootstrap_writer: impl FnOnce(&mut dyn Write, &str) -> Result<(), String> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(64);
        let (out, events) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let key = format!("terminal:{}", SEQUENCE.fetch_add(1, Ordering::Relaxed));
        let project = root.to_string_lossy().into_owned();
        let activity_owner = owner.clone();
        let lease =
            match super::host_budget::Budget::global().reserve(key, owner, project, "terminal") {
                Ok(lease) => lease,
                Err(refusal) => {
                    let _ = out.send(Event::Error(refusal.to_string()));
                    wake.notify();
                    return Self {
                        tx,
                        events,
                        stop,
                        pid: Arc::new(AtomicI32::new(0)),
                        foreground: Arc::new(AtomicI32::new(0)),
                    };
                }
            };
        let stopping = stop.clone();
        let pid = Arc::new(AtomicI32::new(0));
        let child_pid = pid.clone();
        let foreground = Arc::new(AtomicI32::new(0));
        let foreground_pid = foreground.clone();
        std::thread::spawn(move || {
            // `prepareTerminalSession`, off the UI thread (it reads the
            // Agents' Hook configuration).
            let activity_session = uuid::Uuid::new_v4().to_string();
            let mut activity = Vec::new();
            let result = (|| -> anyhow::Result<()> {
                if stopping.load(Ordering::Acquire) {
                    return Ok(());
                }
                let prepared = prepare().map_err(anyhow::Error::msg)?;
                let launch = prepared.command;
                if stopping.load(Ordering::Acquire) {
                    return Ok(());
                }
                activity = super::agent_activity::host::Host::global().prepare_terminal_session(
                    &activity_session,
                    launcher,
                    &root,
                    &activity_owner,
                );
                // Drain any resize/input requests queued before the PTY opened
                // so the shell starts with the caller's dimensions rather than
                // racing `24x80` against fast non-interactive startup.
                let mut initial_size = PtySize {
                    rows: 24,
                    cols: 80,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                let mut early_inputs: Vec<Vec<u8>> = Vec::new();
                while let Ok(request) = rx.try_recv() {
                    match request {
                        Request::Resize(rows, cols) => {
                            initial_size.rows = rows;
                            initial_size.cols = cols;
                        }
                        Request::Input(bytes) => early_inputs.push(bytes),
                    }
                }
                let pair = native_pty_system().openpty(initial_size)?;
                let shell = launch.is_none();
                let (executable, default_args) = match &launch {
                    Some(cmd) => (cmd.executable.clone(), Vec::new()),
                    None => shell::default_interactive_shell(),
                };
                let input_shell = executable.to_string_lossy().into_owned();
                let mut command = CommandBuilder::new(executable);
                if prepared.replace_environment {
                    command.env_clear();
                }
                if shell {
                    for arg in default_args {
                        command.arg(arg);
                    }
                }
                command.cwd(super::paths::process_cwd(&root));
                if !prepared.replace_environment {
                    let path = super::environment::search_path();
                    let cli = shell
                        .then(|| super::environment::computer_cli_path(&path))
                        .flatten();
                    command.env("PATH", cli.unwrap_or(path));
                }
                if let Some(launch) = &launch {
                    command.args(&launch.arguments);
                    for (key, value) in &launch.environment {
                        command.env(key, value);
                    }
                }
                // Discovery can capture TERM=dumb; the actual PTY owns these capabilities.
                command.env("TERM", "xterm-256color");
                command.env("COLORTERM", "truecolor");
                // Which app hosts the terminal, so `puppyone open` reaches
                // this one.
                if let Some(endpoint) = super::cli_control::serving() {
                    command.env("PUPPYONE_CLI_ENDPOINT", endpoint);
                }
                if let Some(bundle) = super::cli_control::bundle_path() {
                    command.env("PUPPYONE_APP_PATH", bundle);
                }
                for (key, value) in &activity {
                    command.env(key, value);
                }
                let mut child = ChildGuard(pair.slave.spawn_command(command)?);
                child_pid.store(child.process_id().unwrap_or(0) as i32, Ordering::Release);
                if let Some(pid) = child.process_id() {
                    // Over its sustained budget the host stops like a close;
                    // the reason reaches the tab before the exit.
                    let (exceeded_stop, exceeded_out, exceeded_wake) =
                        (stopping.clone(), out.clone(), wake.clone());
                    lease.bind_process(pid, super::host_budget::Role::Utility, move |code| {
                        let _ = exceeded_out.try_send(Event::Error(code.message().into()));
                        exceeded_stop.store(true, Ordering::Relaxed);
                        exceeded_wake.notify();
                    });
                }
                lease.ready();
                drop(pair.slave);
                // Declared after the child, so it closes first on every way
                // out: a process stopped while its output waits unread can
                // only finish exiting once nobody holds the PTY open.
                let master = pair.master;
                let mut reader = master.try_clone_reader()?;
                let mut writer = master.take_writer()?;
                let _ = out.send(Event::Started { input_shell });
                wake.notify();
                let output = out.clone();
                let notifier = wake.clone();
                std::thread::spawn(move || {
                    let mut buffer = [0; 8192];
                    while let Ok(n) = reader.read(&mut buffer) {
                        if n == 0 {
                            break;
                        }
                        if output.send(Event::Data(buffer[..n].to_vec())).is_err() {
                            break;
                        }
                        notifier.notify();
                    }
                });
                if let Some(bootstrap) = prepared.bootstrap {
                    bootstrap_writer(&mut writer, &bootstrap).map_err(anyhow::Error::msg)?;
                }
                for bytes in early_inputs {
                    writer.write_all(&bytes)?;
                    writer.flush()?;
                }
                #[cfg(windows)]
                let mut fg_poll_tick = 0u8;
                loop {
                    #[cfg(unix)]
                    foreground_pid.store(
                        master.process_group_leader().unwrap_or(0),
                        Ordering::Release,
                    );
                    #[cfg(windows)]
                    {
                        if fg_poll_tick == 0 {
                            let shell = child_pid.load(Ordering::Acquire) as u32;
                            foreground_pid.store(
                                super::process::foreground_child_pid(shell),
                                Ordering::Release,
                            );
                        }
                        fg_poll_tick = fg_poll_tick.wrapping_add(1) % 4;
                    }
                    if stopping.load(Ordering::Relaxed) {
                        #[cfg(unix)]
                        unsafe {
                            if let Some(pid) = master.process_group_leader()
                                && pid > 0
                            {
                                libc::kill(-pid, libc::SIGHUP);
                            }
                            if let Some(pid) = child.process_id() {
                                libc::kill(-(pid as i32), libc::SIGHUP);
                            }
                        }
                        #[cfg(windows)]
                        if let Some(pid) = child.process_id() {
                            super::process::terminate_descendants(pid);
                        }
                        drop((writer, master));
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                    if let Some(status) = child.try_wait()? {
                        let _ = out.send(Event::Exit(status.exit_code()));
                        wake.notify();
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(Request::Input(bytes)) => {
                            writer.write_all(&bytes)?;
                            writer.flush()?;
                        }
                        Ok(Request::Resize(rows, cols)) => master.resize(PtySize {
                            rows,
                            cols,
                            pixel_width: 0,
                            pixel_height: 0,
                        })?,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            drop((writer, master));
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        _ => {}
                    }
                }
                child_pid.store(0, Ordering::Release);
                foreground_pid.store(0, Ordering::Release);
                Ok(())
            })();
            // The child was waited for (or never started): release the slot
            // and end the session's file activity (`onExit`).
            child_pid.store(0, Ordering::Release);
            foreground_pid.store(0, Ordering::Release);
            drop(lease);
            if !activity.is_empty() {
                super::agent_activity::host::Host::global()
                    .close_terminal_session(&activity_session);
            }
            if let Err(e) = result {
                let _ = out.send(Event::Error(e.to_string()));
                wake.notify();
            }
        });
        Self {
            tx,
            events,
            stop,
            pid,
            foreground,
        }
    }
    pub fn input(&self, bytes: Vec<u8>) -> Result<(), String> {
        if bytes.len() > 1024 * 1024 {
            return Err(crate::localization::t("native.terminal.pasteTooLarge").into());
        }
        self.tx
            .try_send(Request::Input(bytes))
            .map_err(|e| e.to_string())
    }
    /// A job other than the shell holds the PTY's foreground: a command is
    /// running (what terminals ask about before they close).
    pub fn foreground_job(&self) -> bool {
        #[cfg(any(unix, windows))]
        {
            let (foreground, shell) = (
                self.foreground.load(Ordering::Acquire),
                self.pid.load(Ordering::Acquire),
            );
            foreground > 0 && shell > 0 && foreground != shell
        }
        #[cfg(not(any(unix, windows)))]
        false
    }
    pub fn resize(&self, rows: u16, cols: u16) {
        let _ = self.tx.try_send(Request::Resize(rows, cols));
    }
}
fn write_bootstrap(writer: &mut dyn Write, input: &str) -> Result<(), String> {
    writer
        .write_all(input.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|_| "TERMINAL_AGENT_START_FAILED".to_owned())
}
/// The far side of a [`Terminal::bridged`] session: what it is asked, and
/// where its output goes.
pub struct Bridge {
    pub requests: Receiver<Request>,
    pub outlet: Outlet,
}
pub struct Outlet {
    events: SyncSender<Event>,
    wake: Wake,
    stop: Arc<AtomicBool>,
}
impl Outlet {
    /// Hands `event` to the session; `false` once it is gone.
    pub fn send(&self, event: Event) -> bool {
        let sent = self.events.send(event).is_ok();
        self.wake.notify();
        sent && !self.stopped()
    }
    /// The view draws again (its state changed without output).
    pub fn notify(&self) {
        self.wake.notify();
    }
    /// The session was closed here.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(unix)]
        for pid in [
            self.foreground.load(Ordering::Acquire),
            self.pid.load(Ordering::Acquire),
        ] {
            if pid > 0 {
                unsafe {
                    libc::kill(-pid, libc::SIGHUP);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/terminal/integration/po_platform/terminal.rs"]
mod integration_tests;

#[cfg(all(test, unix, feature = "native-probes"))]
#[path = "../../../../../tests/regression/terminal/native/po_platform/terminal.rs"]
mod e2e_native_tests;
