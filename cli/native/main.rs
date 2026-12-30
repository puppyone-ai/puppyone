//! Terminal client shipped beside Desktop. No Server bootstrap or incoming Server requests.
mod account;
mod commands;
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

use commands::Action;
use po_client::application::computers::remote_commands::Scope;
use po_client::server_access::{AVAILABLE, connections::runtime, execute::cli};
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
  puppyone ls [--json]
  puppyone @COMPUTER inspect [--json]
  puppyone @COMPUTER app ls [--json]
  puppyone @COMPUTER app inspect|install|update|repair|uninstall ID [--json]
      Personal computers only. Each app action requires its own grant on the target.
  puppyone @COMPUTER execute [--scope computer | --folder NAME_OR_ID] 'COMMAND'

Use an exact computer name or ID. Quote '@COMPUTER' in PowerShell.
Pass COMMAND as one literal argument for the target shell. Each command
runs once. Do not retry an unknown outcome. Personal terminals sign in
separately from Desktop and confirm each command on this computer.
Chat uses only selected aliases from puppyone ls and their assigned scope.
Account commands and explicit scope changes are unavailable in Chat.";

fn diagnostic(action: Action<'_>, reason: &str) -> String {
    if matches!(
        action,
        Action::Whoami { json: true }
            | Action::List { json: true }
            | Action::Inspect { json: true, .. }
            | Action::App { json: true, .. }
    ) {
        let code = reason
            .split_once(": ")
            .map(|(code, _)| code)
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
    let code = match args.as_deref().ok().and_then(Action::parse) {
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
        Some(action) => match run(action) {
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

fn run(action: Action<'_>) -> Result<u32, String> {
    // Check both signals before opening the personal account or credential store.
    if let Some(result) = cli::managed() {
        let context = result?;
        let mut out = io::stdout();
        return runtime().block_on(async {
            match action {
                Action::List { json } => {
                    cli::write_list(&context.list().await?, json, &mut out)?;
                    Ok(0)
                }
                Action::Inspect { computer, json } => {
                    let row = context.inspect(computer).await?;
                    commands::inspect(&row, None, json, &mut out)?;
                    Ok(0)
                }
                Action::Execute {
                    computer,
                    script,
                    scope: Scope::Auto,
                } => {
                    context
                        .execute(computer, script, &mut out, &mut io::stderr())
                        .await
                }
                Action::App { .. } => {
                    Err("not_allowed: Apps access is unavailable in this Chat session.".into())
                }
                Action::Execute { .. } => {
                    Err("Explicit scope changes are unavailable in Chat.".into())
                }
                _ => Err("Account commands are unavailable in Chat.".into()),
            }
        });
    }
    if !AVAILABLE && !matches!(action, Action::Logout) {
        return Err("unavailable: Remote computers are unavailable in this build.".into());
    }
    runtime().block_on(async {
        let mut session = account::Session::open().await?;
        let result = match session.authorize(action).await {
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
    })
}

#[cfg(test)]
#[path = "../../tests/regression/computers/integration/po_app/computer.rs"]
mod integration_tests;
