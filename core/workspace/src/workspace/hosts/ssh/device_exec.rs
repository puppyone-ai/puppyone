//! Separate endpoint for owner-approved, computer-wide SSH exec. The grant
//! UUID is a revocable policy version, never a path or a bearer credential.
use super::super::{
    exec::{Execution, Prepared, Run},
    files::Grant,
};
use super::*;
use std::path::Path;

struct DeviceExec {
    current: tokio::sync::watch::Receiver<Option<String>>,
}

impl HostSsh {
    pub(in super::super) fn set_device_grant(&self, grant: Option<String>) {
        let old = self.device_grant.send_replace(grant);
        if let Some(id) = old {
            // All endpoint clones share the live channel and connection tables.
            for (scope, _, stop) in self.channel_stops.lock().unwrap().values() {
                if scope == &id {
                    let _ = stop.send(true);
                }
            }
            for (scope, stop) in self.connections.lock().unwrap().values() {
                if scope == &id {
                    let _ = stop.send(true);
                }
            }
        }
    }

    pub(in super::super) fn device_endpoint(&self, grant: &str) -> Option<Self> {
        if self.restricted_keys.is_none() || self.device_grant.borrow().as_deref() != Some(grant) {
            return None;
        }
        let policy = Arc::new(DeviceExec {
            current: self.device_grant.subscribe(),
        });
        let mut server = self.clone();
        server.device_endpoint = true;
        server.folders = policy.clone();
        server.execution = Some(policy);
        server.git = None;
        server.agent_sessions = None;
        server.agent_bridge_dir = None;
        Some(server)
    }
}

impl Folders for DeviceExec {
    fn resolve(&self, id: &str) -> Option<Grant> {
        // This adapter supplies a working directory to the existing process
        // supervisor only. SSH rejects every scope except single-use Exec.
        (self.current.borrow().as_deref() == Some(id)).then(|| Grant {
            root: crate::platform::paths::home_dir(),
            active: true,
            capabilities: vec![Capability::Read, Capability::Write, Capability::Shell],
        })
    }
}

impl Execution for DeviceExec {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        let Run::Scoped(command) = run else {
            return Err("not_allowed");
        };
        if !crate::platform::process::unprivileged_user()
            || root != crate::platform::paths::home_dir()
            || !root.is_dir()
        {
            return Err("not_allowed");
        }
        #[cfg(windows)]
        let (program, mut args) = (
            PathBuf::from(std::env::var_os("SystemRoot").ok_or("shell_unavailable")?)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
            ],
        );
        #[cfg(unix)]
        let (program, mut args) = (
            PathBuf::from(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/sh"
            }),
            vec!["-c".into()],
        );
        if !program.is_absolute() || !program.is_file() {
            return Err("shell_unavailable");
        }
        args.push(command.clone());
        let env = [
            "PATH",
            "HOME",
            "USER",
            "LOGNAME",
            "LANG",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SystemRoot",
            "USERPROFILE",
            "USERNAME",
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
            "ComSpec",
            "PATHEXT",
            "XDG_RUNTIME_DIR",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok().map(|v| (key.to_owned(), v)))
        .collect();
        Ok(Prepared { program, args, env })
    }
}
