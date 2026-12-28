//! Opt-in Linux execution for a Windows Server. Windows files are served
//! natively. Only the selected WSL distribution runs guest processes.
//! The distribution is configured by the owner, never by a remote request.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslSandbox {
    program: PathBuf,
    distro: String,
    home: String,
}

fn valid_name(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl WslSandbox {
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Never start, install, or configure a distribution in default builds
    /// without explicit local configuration. Probe the real isolation options.
    #[cfg(windows)]
    pub(super) fn probe() -> Option<Self> {
        let distro = std::env::var("PUPPYONE_HOST_WSL_DISTRO").ok()?;
        if !valid_name(&distro) {
            return None;
        }
        let program = PathBuf::from(std::env::var_os("SystemRoot")?)
            .join("System32")
            .join("wsl.exe");
        if !program.is_file() {
            return None;
        }
        let mut sandbox = Self {
            program,
            distro,
            home: String::new(),
        };
        let home = sandbox.query(&["/bin/pwd", "-P"])?;
        if !valid_name(home.strip_prefix("/home/")?) {
            return None;
        }
        sandbox.home = home;
        let mut args = vec!["/usr/bin/bwrap".into()];
        args.extend(Self::base_args());
        args.extend(["--".into(), "/usr/bin/true".into()]);
        let parameters: Vec<_> = args.iter().map(String::as_str).collect();
        sandbox.query(&parameters)?;
        Some(sandbox)
    }

    /// Check the sandbox's own PATH without executing the requested program
    /// or mounting a workspace. No Windows PATH or interactive shell profile.
    pub fn has_program(&self, name: &str) -> bool {
        if !valid_name(name) {
            return false;
        }
        let base = Self::base_args();
        let mut args = vec!["/usr/bin/bwrap"];
        args.extend(base.iter().map(String::as_str));
        args.extend(["--", "/bin/sh", "-c", r#"command -v "$1""#, "sh", name]);
        self.query(&args).is_some_and(|path| path.starts_with('/'))
    }

    fn prefix(&self) -> Vec<String> {
        [
            "--distribution",
            self.distro.as_str(),
            "--cd",
            "~",
            "--exec",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    }

    fn query(&self, args: &[&str]) -> Option<String> {
        let prefix = self.prefix();
        let command: Vec<_> = prefix
            .iter()
            .map(String::as_str)
            .chain(args.iter().copied())
            .collect();
        let bytes = super::run_clean(
            &self.program,
            &command,
            self.program.parent()?,
            std::time::Duration::from_secs(8),
            &std::sync::atomic::AtomicBool::new(false),
            &[],
        )
        .ok()?
        .stdout;
        let value = String::from_utf8(bytes).ok()?;
        let value = value.trim_end_matches(['\r', '\n']);
        (!value.chars().any(char::is_control)).then(|| value.to_owned())
    }

    fn base_args() -> Vec<String> {
        // Start with an empty filesystem, excluding the distro's
        // home, /mnt, desktop sockets or Windows interop environment.
        [
            "--unshare-user",
            "--disable-userns",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/local/bin:/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/home/guest",
            "--setenv",
            "TERM",
            "xterm-256color",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--dir",
            "/home/guest",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/bin",
            "/bin",
            "--ro-bind",
            "/lib",
            "/lib",
            "--ro-bind-try",
            "/lib64",
            "/lib64",
            "--ro-bind-try",
            "/etc/ssl/certs",
            "/etc/ssl/certs",
            "--ro-bind-try",
            "/etc/resolv.conf",
            "/etc/resolv.conf",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    }

    /// Only local drive paths that the selected distribution can map back
    /// to exactly the same location are eligible. UNC and device names fail.
    fn drive_path(root: &str) -> Option<&str> {
        let path = root.strip_prefix(r"\\?\").unwrap_or(root);
        if !path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || path.get(1..3) != Some(":\\")
            || path.len() <= 3
            || path[3..]
                .split('\\')
                .any(super::super::fs::is_invalid_windows_filename)
        {
            return None;
        }
        Some(path)
    }

    fn valid_source(source: &str) -> bool {
        source.starts_with("/mnt/")
            && !source.contains(['\n', '\r', '\0'])
            && !source[5..].split('/').any(|p| matches!(p, "" | "." | ".."))
    }

    fn prepare_args(
        &self,
        source: &str,
        tool: &str,
        args: &[String],
        state: &[String],
    ) -> Option<Vec<String>> {
        if !valid_name(tool) || !Self::valid_source(source) {
            return None;
        }
        let mut invocation = self.prefix();
        invocation.push("/usr/bin/bwrap".into());
        invocation.extend(Self::base_args());
        invocation.extend([
            "--bind".into(),
            source.into(),
            "/workspace".into(),
            "--chdir".into(),
            "/workspace".into(),
        ]);
        for name in state {
            if !name.starts_with('.')
                || name.contains(['\\', ':'])
                || name.split('/').any(|p| matches!(p, "" | "." | ".."))
            {
                return None;
            }
            let host = format!("{}/{name}", self.home);
            invocation.extend(["--bind-try".into(), host, format!("/home/guest/{name}")]);
        }
        invocation.push("--".into());
        invocation.push(tool.into());
        invocation.extend_from_slice(args);
        Some(invocation)
    }

    pub fn prepare(
        &self,
        root: &Path,
        tool: &str,
        args: &[String],
        state: &[String],
    ) -> Option<Vec<String>> {
        let source = self.mapped_drive(root)?;
        self.prepare_args(&source, tool, args, state)
    }

    fn mapped_drive(&self, root: &Path) -> Option<String> {
        let drive = Self::drive_path(root.to_str()?)?;
        let source = self.query(&["/usr/bin/wslpath", "-a", "-u", drive])?;
        let back = self.query(&["/usr/bin/wslpath", "-a", "-w", &source])?;
        if !back.eq_ignore_ascii_case(drive) {
            return None;
        }
        if !Self::valid_source(&source) {
            return None;
        }
        Some(source)
    }

    pub fn prepare_scoped(&self, root: &Path, command: &str) -> Option<Vec<String>> {
        let source = self.mapped_drive(root)?;
        let mut args = self.prefix();
        args.push("/usr/bin/bwrap".into());
        args.extend(scoped_shell_args(&source, command));
        Some(args)
    }
}

/// Same empty mount namespace for native Linux and WSL. No user home,
/// provider state, network or shared temporary directory.
pub fn scoped_shell_args(source: &str, command: &str) -> Vec<String> {
    let mut args = WslSandbox::base_args();
    args.extend(
        [
            "--unshare-net",
            "--bind",
            source,
            "/workspace",
            "--chdir",
            "/workspace",
            "--",
            "/bin/sh",
            "-c",
            command,
        ]
        .map(String::from),
    );
    args
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/process/wsl.rs"]
mod unit_tests;
