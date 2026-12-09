//! `terminal-shell-host.mjs`: a trusted Agent is the shell's first foreground
//! command. Quoting preserves arguments and exit leaves a usable prompt.
use super::LaunchCommand;
use crate::platform::paths::flavor::{posix_basename, win32_basename};
use std::collections::BTreeMap;

pub type Environment = BTreeMap<String, String>;
#[derive(Clone, Debug)]
pub struct AgentCommand {
    pub executable_path: String,
    pub args: Vec<String>,
    pub display_name: Option<String>,
    pub path_entries: Vec<String>,
    /// Some means discovery has initialized this environment already.
    pub environment: Option<Environment>,
}
#[derive(Clone, Debug)]
pub struct ShellHost {
    pub command: LaunchCommand,
    pub bootstrap_input: Option<String>,
    pub display_shell: String,
    pub login_shell: bool,
    pub path_entries: Vec<String>,
    pub default_colors: Option<super::environment::DefaultColors>,
}
impl ShellHost {
    pub fn system(agent: Option<&AgentCommand>) -> Result<Self, String> {
        let env: Environment = std::env::vars().collect();
        #[cfg(target_os = "windows")]
        let env = {
            let mut env = env;
            if let Some(preferred) = preferred_windows_shell() {
                env.insert(
                    "PUPPYONE_WINDOWS_SHELL".into(),
                    preferred.to_string_lossy().into_owned(),
                );
            }
            env
        };
        Self::build(agent, &env, current_platform())
    }
    pub fn with_colors(mut self, colors: super::environment::DefaultColors) -> Self {
        self.default_colors = Some(colors);
        self
    }

    pub fn prepare_environment(&mut self, app_version: &str, host: &Environment, platform: &str) {
        let source = std::mem::take(&mut self.command.environment)
            .into_iter()
            .collect();
        let mut environment = super::environment::build(
            &source,
            app_version,
            host,
            self.default_colors,
            self.login_shell,
            platform,
        );
        super::environment::prepend_paths(&mut environment, &self.path_entries, platform);
        self.command.environment = environment.into_iter().collect();
    }
    pub fn build(
        agent: Option<&AgentCommand>,
        inherited: &Environment,
        platform: &str,
    ) -> Result<Self, String> {
        let captured = agent.and_then(|a| a.environment.as_ref());
        let environment = captured.unwrap_or(inherited);
        let read = |key: &str| environment.get(key).filter(|s| !s.is_empty()).cloned();
        let file = if platform == "win32" {
            read("PUPPYONE_WINDOWS_SHELL")
                .or_else(|| read("ComSpec"))
                .or_else(|| read("COMSPEC"))
                .unwrap_or_else(|| "cmd.exe".into())
        } else {
            read("SHELL").unwrap_or_else(|| {
                if platform == "darwin" {
                    "/bin/zsh".into()
                } else {
                    "/bin/bash".into()
                }
            })
        };
        let shell = if platform == "win32" {
            win32_basename(&file)
        } else {
            posix_basename(&file)
        };
        let mut args: Vec<String> = if platform != "win32" && matches!(shell, "bash" | "zsh") {
            vec!["-l".into()]
        } else {
            vec![]
        };
        let mut bootstrap_input = agent.map(|a| serialize(a, platform, &file)).transpose()?;
        // The Agent command is typed into cmd: never run AutoRun hooks or
        // expand `!name!` delayed variables inside its arguments.
        if agent.is_some() && platform == "win32" && shell.eq_ignore_ascii_case("cmd.exe") {
            args = vec!["/d".into(), "/v:off".into()];
        }
        if captured.is_some() {
            args = match shell {
                "bash" => vec!["--noprofile".into(), "--norc".into()],
                "zsh" => vec!["-f".into()],
                "fish" => vec!["--no-config".into()],
                _ if platform == "win32" && powershell(shell) => vec!["-NoProfile".into()],
                _ if platform == "win32" => vec!["/d".into(), "/v:off".into()],
                _ => args,
            };
        }
        if platform != "win32" && matches!(shell, "bash" | "zsh") {
            if let Some(command) = bootstrap_input.take() {
                args.extend([
                    "-i".into(),
                    "-c".into(),
                    format!(
                        "if {}; then :; fi; exec {} -l",
                        command.trim_end_matches('\r'),
                        quote_posix(&file)
                    ),
                ]);
            }
        } else if shell == "fish"
            && captured.is_some()
            && let Some(command) = bootstrap_input.take()
        {
            args.extend([
                "--interactive".into(),
                "--command".into(),
                format!(
                    "{}; exec {} --login",
                    command.trim_end_matches('\r'),
                    quote_posix(&file)
                ),
            ]);
        }
        // Windows shells have no login mode; `/d /v:off` are not one.
        let login_shell = platform != "win32" && captured.is_none() && !args.is_empty();
        let display_shell = agent
            .and_then(|a| a.display_name.clone())
            .unwrap_or_else(|| shell.into());
        let mut environment = environment.clone();
        if agent.is_some() && shell == "zsh" {
            environment.insert("DISABLE_AUTO_UPDATE".into(), "true".into());
        }
        Ok(Self {
            command: LaunchCommand {
                executable: file.into(),
                arguments: args,
                environment: environment.into_iter().collect(),
            },
            bootstrap_input,
            display_shell,
            login_shell,
            path_entries: agent.map_or_else(Vec::new, |a| a.path_entries.clone()),
            default_colors: None,
        })
    }
}
fn powershell(value: &str) -> bool {
    value.eq_ignore_ascii_case("powershell.exe") || value.eq_ignore_ascii_case("pwsh.exe")
}
fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
fn quote_powershell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}
fn quote_batch(value: &str) -> Result<String, String> {
    if value.contains(['"', '%', '\r', '\n', '\0']) {
        return Err("This Windows batch entrypoint cannot preserve the requested argument. Use a native executable.".into());
    }
    Ok(format!("\"{value}\""))
}
/// cmd expansion and quote breaks are refused before CRT-compatible quoting
/// preserves spaces and trailing backslashes for a native executable.
fn quote_cmd(value: &str) -> Result<String, String> {
    if value.contains(['"', '%', '\r', '\n', '\0']) {
        return Err("This Windows command processor cannot preserve the requested argument. Use PowerShell.".into());
    }
    Ok(quote_windows(value))
}
fn quote_windows(value: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for character in value.chars() {
        if character == '\\' {
            slashes += 1;
            continue;
        }
        if character == '"' {
            quoted.push_str(&"\\".repeat(slashes * 2 + 1));
            quoted.push('"');
            slashes = 0;
            continue;
        }
        quoted.push_str(&"\\".repeat(slashes));
        quoted.push(character);
        slashes = 0;
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}
/// Inert shell words; the path and fixed arguments have already passed the
/// host's installation boundary. Batch formats reject lossy cmd expansion.
pub fn serialize(agent: &AgentCommand, platform: &str, shell: &str) -> Result<String, String> {
    let command: Vec<&str> = std::iter::once(agent.executable_path.as_str())
        .chain(agent.args.iter().map(String::as_str))
        .collect();
    if platform != "win32" {
        return Ok(format!(
            "{}\r",
            command
                .iter()
                .map(|v| quote_posix(v))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    let batch = [".cmd", ".bat"].iter().any(|extension| {
        agent
            .executable_path
            .to_ascii_lowercase()
            .ends_with(extension)
    });
    if batch {
        for value in &command {
            quote_batch(value)?;
        }
    }
    if powershell(win32_basename(shell)) {
        return Ok(format!(
            "& {}\r",
            command
                .iter()
                .map(|v| quote_powershell(v))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    let words = command
        .iter()
        .map(|v| if batch { quote_batch(v) } else { quote_cmd(v) })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("{}\r", words.join(" ")))
}

pub(super) fn current_platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

/// Discovers the preferred interactive Windows shell (`pwsh.exe`, then Windows
/// PowerShell `powershell.exe`, falling back to `ComSpec` / `cmd.exe`).
#[cfg(target_os = "windows")]
pub(super) fn preferred_windows_shell() -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH");
    for exe in ["pwsh.exe", "powershell.exe"] {
        if let Some(paths) = &path_var {
            for dir in std::env::split_paths(paths) {
                let candidate = dir.join(exe);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Some(sys_root) = std::env::var_os("SystemRoot") {
        let ps = std::path::PathBuf::from(sys_root)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        if ps.is_file() {
            return Some(ps);
        }
    }
    None
}

/// Default interactive shell `(executable, args)` when no prepared
/// [`ShellHost`] recipe is passed to [`super::Terminal`].
pub(crate) fn default_interactive_shell() -> (std::path::PathBuf, Vec<String>) {
    #[cfg(target_os = "windows")]
    {
        if let Some(ps) = preferred_windows_shell() {
            return (ps, vec!["-NoLogo".into()]);
        }
        let cmd = std::env::var_os("ComSpec")
            .or_else(|| std::env::var_os("COMSPEC"))
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("cmd.exe"));
        (cmd, Vec::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let fallback = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/bash"
        };
        let exe = std::env::var_os("SHELL")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| std::path::PathBuf::from(fallback));
        (exe, vec!["-l".into()])
    }
}

#[cfg(test)]
#[path = "shell/tests.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "shell"]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[cfg(target_os = "macos")]
    mod pty_tests;

    #[cfg(unix)]
    mod bootstrap_tests;
}
