//! Terminal client shipped beside Desktop. No Server bootstrap or incoming Server requests.
mod account;
mod commands;
mod parser;
mod skill;

// Both native targets and the npm router take their public version from
// the same manifest. Desktop and Host can ship this CLI on different schedules.
fn version() -> &'static str {
    #[derive(serde::Deserialize)]
    struct Manifest<'a> {
        version: &'a str,
    }
    serde_json::from_str::<Manifest>(include_str!("../package.json"))
        .expect("invalid PuppyOne CLI manifest")
        .version
}

use parser::Action;
#[cfg(test)]
use po_client::application::computers::remote_commands::Scope;
use po_client::server_access::{AVAILABLE, apps::managed as cli, connections::runtime};
use std::io::{self, Write};

const HELP: &str = "PuppyOne CLI

  puppyone skill                           Print this build's Agent guide offline
  puppyone skill install [--all]           Register the Skill for this user
  puppyone skill uninstall                 Remove unchanged native entries
  puppyone version --json                  Report CLI and containing build versions
  puppyone account login
  puppyone account logout
  puppyone account whoami [--json]
  puppyone login | logout | whoami         Native compatibility aliases
  puppyone ls [--online] [--os macos|windows|linux] [--type personal|cloud]
  puppyone -c COMPUTER inspect
  puppyone -c COMPUTER apps ls [--available] [--enabled] [--updates] [--type system|app]
  puppyone -c COMPUTER apps search QUERY
  puppyone -c COMPUTER apps inspect|install|update|repair|uninstall|enable|disable ID
  puppyone -c COMPUTER apps skill ID | apps describe ID [OPERATION]
  puppyone -c COMPUTER apps status|cancel RUN_ID
  puppyone -c COMPUTER run [-it] [-d] [-w DIR] [-e KEY=VALUE]... ID [-- ARG...]

Use -c or --computer with an exact name, ID or local. In private Chat use a listed ID or pinned alias. @ narrows scope.
Use --json or --timeout 30s before --. After -- every argument belongs to the App.
-i forwards stdin. -t merges both streams into a PTY. -d requires a background grant.
No implicit shell. Never retry an unknown outcome automatically.";

fn diagnostic(action: Action<'_>, reason: &str) -> String {
    if matches!(
        action,
        Action::Whoami { json: true }
            | Action::List { json: true, .. }
            | Action::Run { json: true, .. }
            | Action::Inspect { json: true, .. }
            | Action::App { json: true, .. }
    ) {
        let code = reason
            .split(": ")
            .next()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .unwrap_or("cli_error");
        serde_json::json!({"error":{"code":code,"message":reason}}).to_string()
    } else {
        format!("puppyone: {reason}")
    }
}

fn main() {
    let args = std::env::args_os()
        .skip(1)
        .map(|v| v.into_string())
        .collect::<Result<Vec<_>, _>>();
    let plan = args.as_deref().ok().and_then(Action::plan);
    let deadline = plan.as_ref().and_then(|p| p.1);
    let code = match plan.map(|p| p.0) {
        Some(Action::Help) => {
            let _ = writeln!(io::stdout(), "{HELP}");
            0
        }
        Some(Action::Version) => {
            println!("puppyone {}", version());
            0
        }
        Some(Action::VersionJson) => {
            println!(
                "{}",
                serde_json::json!({
                    "cli": version(),
                    "build": option_env!("PUPPYONE_BUILD_VERSION").filter(|v| !v.is_empty()),
                    "distribution": "native",
                    "apps_protocol": 2,
                    "platform": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                })
            );
            0
        }
        Some(Action::Skill) => {
            i32::from(skill::guide(&mut io::stdout().lock(), version()).is_err())
        }
        Some(Action::ManageSkill(mode)) => match skill::manage(mode) {
            Ok(()) => 0,
            Err(reason) => {
                let _ = writeln!(io::stderr(), "puppyone skill: {reason}");
                125
            }
        },
        Some(action) => match run(action.clone(), deadline) {
            Ok(code) => code as i32,
            Err(reason) => {
                let _ = writeln!(io::stderr(), "{}", diagnostic(action, &reason));
                125
            }
        },
        None => {
            let _ = writeln!(io::stderr(), "{HELP}");
            2
        }
    };
    std::process::exit(code);
}

fn run(action: Action<'_>, deadline: Option<u64>) -> Result<u32, String> {
    let timed = async {
        if let Some(ms) = deadline {
            let mutating = matches!(&action, Action::Run { .. } | Action::Execute { .. })
                || matches!(&action,Action::App{action:a,..} if a.writes());
            tokio::time::timeout(std::time::Duration::from_millis(ms), dispatch(action))
                .await
                .map_err(|_| {
                    if mutating {
                        "outcome_unknown: Deadline reached. Check the target before retrying."
                    } else {
                        "timeout: Request timed out."
                    }
                })?
        } else {
            dispatch(action).await
        }
    };
    runtime().block_on(timed)
}
async fn dispatch(action: Action<'_>) -> Result<u32, String> {
    if let Some(result) = cli::managed() {
        return commands::managed(result?, action).await;
    }
    if action.target() == Some("local") {
        return commands::local(action).await;
    }
    if !AVAILABLE && !matches!(action, Action::Logout) {
        return Err("unavailable: Remote computers are unavailable in this build.".into());
    }
    {
        let mut session = account::Session::open().await?;
        let result = match session.authorize(&action).await {
            Ok(Some(servers)) => {
                let (mut out, mut err) = (io::stdout(), io::stderr());
                tokio::select! {
                    biased;
                    _ = session.revoked() => Err("outcome_unknown: PuppyOne login ended. Any running command has an unknown outcome. Do not retry automatically.".into()),
                    result = commands::execute(&servers, action, &mut out, &mut err, |details| {
                        session.current() && po_platform::platform::desktop::confirm_computer_command(details) && session.current()
                    }) => result,
                }
            }
            Ok(None) => Ok(0),
            Err(error) => Err(error),
        };
        session.close().await?;
        result
    }
}

#[cfg(test)]
#[path = "../../tests/regression/computers/integration/po_app/computer.rs"]
mod integration_tests;
