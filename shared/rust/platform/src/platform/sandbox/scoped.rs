//! Per-command sandbox for a Computer credential. Keep the interactive
//! Desktop terminal's tool caches, provider state and network out of it.
use super::{FolderSandbox, Mechanism, PROTECTED_HOME_PATHS, Prepared, real_or_self};
use crate::platform::{paths, process};
use std::path::Path;

// Pass the canonical grant as a parameter, never as profile source.
// dyld-support admits the system loader without importing desktop services.
const PROFILE: &str = r#"(version 1)
(deny default)
(import "dyld-support.sb")
(allow process-exec process-fork sysctl-read file-map-executable)
(allow file-read-metadata (path-ancestors (param "ROOT")))
(allow file-read*
  (subpath "/System/Library") (subpath "/usr/bin") (subpath "/usr/sbin")
  (subpath "/usr/lib") (subpath "/usr/libexec") (subpath "/usr/share")
  (subpath "/bin") (subpath "/sbin")
  (subpath "/Library/Developer/CommandLineTools")
  (subpath "/Applications/Xcode.app/Contents/Developer")
  (literal "/private/var/select/sh") (subpath "/private/var/empty")
  (literal "/dev/urandom") (literal "/dev/random"))
(allow file-read* file-write* (literal "/dev/null") (literal "/dev/zero")
  (subpath (param "ROOT")))
(deny network*)
"#;

impl FolderSandbox {
    pub(super) fn prepare_scoped(
        &self,
        root: &Path,
        command: &str,
    ) -> Result<Prepared, &'static str> {
        let mechanism = self.mechanism.as_ref().ok_or("sandbox_unavailable")?;
        let root = paths::canonical_user_path(root).map_err(|_| "root_changed")?;
        let home = real_or_self(&self.home);
        let overlaps = |p: &Path| p.starts_with(&root) || root.starts_with(p);
        if !root.is_dir()
            || root.parent().is_none()
            || !home.is_absolute()
            || home.starts_with(&root)
            || self.app_data.iter().any(|p| overlaps(&real_or_self(p)))
            || PROTECTED_HOME_PATHS
                .iter()
                .any(|p| overlaps(&real_or_self(&home.join(p))))
        {
            return Err("folder_unavailable");
        }
        let path = root.to_str().ok_or("root_changed")?;
        let mut env = Vec::new();
        let (program, args) = match mechanism {
            Mechanism::Seatbelt(tool) => {
                // Use the signed tools directly instead of xcrun's mutable
                // cache. No shell rc files, host Git config or SSH agent.
                env = vec![
                    ("PATH".into(), "/Library/Developer/CommandLineTools/usr/bin:/Applications/Xcode.app/Contents/Developer/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin".into()),
                    ("HOME".into(), "/private/var/empty".into()),
                    ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                    ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                ];
                (
                    tool.clone(),
                    vec![
                        "-D".into(),
                        format!("ROOT={path}"),
                        "-p".into(),
                        PROFILE.into(),
                        "/bin/sh".into(),
                        "-c".into(),
                        command.into(),
                    ],
                )
            }
            Mechanism::Bubblewrap(tool) => {
                (tool.clone(), process::scoped_shell_args(path, command))
            }
            Mechanism::Wsl(wsl) => (
                wsl.program().to_owned(),
                wsl.prepare_scoped(&root, command)
                    .ok_or("sandbox_unavailable")?,
            ),
        };
        Ok(Prepared { program, args, env })
    }
}
