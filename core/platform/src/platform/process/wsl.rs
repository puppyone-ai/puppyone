//! Opt-in Linux execution for a Windows Host. Windows files are served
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
        let mut args = sandbox.base_args();
        args.extend(["--".into(), "/usr/bin/true".into()]);
        let parameters: Vec<_> = args.iter().map(String::as_str).collect();
        sandbox.query(&parameters)?;
        Some(sandbox)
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

    fn base_args(&self) -> Vec<String> {
        // Start with an empty filesystem, excluding the distro's
        // home, /mnt, desktop sockets or Windows interop environment.
        [
            "/usr/bin/bwrap",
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

    fn prepare_args(
        &self,
        source: &str,
        tool: &str,
        args: &[String],
        state: &[String],
    ) -> Option<Vec<String>> {
        if !valid_name(tool)
            || !source.starts_with("/mnt/")
            || source.contains(['\n', '\r', '\0'])
            || source[5..].split('/').any(|p| matches!(p, "" | "." | ".."))
        {
            return None;
        }
        let mut invocation = self.prefix();
        invocation.extend(self.base_args());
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
        let drive = Self::drive_path(root.to_str()?)?;
        let source = self.query(&["/usr/bin/wslpath", "-a", "-u", drive])?;
        let back = self.query(&["/usr/bin/wslpath", "-a", "-w", &source])?;
        if !back.eq_ignore_ascii_case(drive) {
            return None;
        }
        self.prepare_args(&source, tool, args, state)
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn windows_guest_mounts_only_the_selected_drive_folder_and_provider_state() {
        let wsl = WslSandbox {
            program: "wsl.exe".into(),
            distro: "PuppyOne-Test".into(),
            home: "/home/test".into(),
        };
        for bad in [
            r"C:\",
            r"\\server\share",
            r"C:\a\..\b",
            r"C:\folder:stream",
            r"C:\NUL.txt",
        ] {
            assert!(WslSandbox::drive_path(bad).is_none(), "{bad}");
        }
        assert_eq!(
            WslSandbox::drive_path(r"\\?\C:\Work\项目"),
            Some(r"C:\Work\项目")
        );
        let args = wsl
            .prepare_args("/mnt/c/Work/项目 one", "git", &["status".into()], &[])
            .unwrap();
        assert!(
            args.windows(3)
                .any(|w| w == ["--bind", "/mnt/c/Work/项目 one", "/workspace"])
        );
        assert!(
            !args
                .iter()
                .any(|a| matches!(a.as_str(), "/" | "/mnt" | "/mnt/c" | "/home/test"))
        );
        assert!(args.iter().any(|a| a == "--clearenv"));
        assert!(args.ends_with(&["--".into(), "git".into(), "status".into()]));
        assert!(wsl.prepare_args("/mnt/c/a", "--help", &[], &[]).is_none());
        assert!(
            wsl.prepare_args("/mnt/c/a", "tool", &[], &["../secret".into()])
                .is_none()
        );
        let agent = wsl
            .prepare_args("/mnt/c/a", "tool", &[], &[".tool".into()])
            .unwrap();
        assert!(
            agent
                .windows(3)
                .any(|w| w == ["--bind-try", "/home/test/.tool", "/home/guest/.tool"])
        );
    }
}
