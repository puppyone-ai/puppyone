//! Terminal client shipped beside Desktop. No Host bootstrap or incoming Host requests.
mod account;
mod commands;

use commands::Action;
use po_workspace::workspace::hosts::{AVAILABLE, remote::runtime};
use std::io::{self, Write};

const HELP: &str = "PuppyOne Computer CLI

  computer login
  computer logout
  computer ssh COMPUTER 'COMMAND'

Use an exact computer name or ID. Quote the command as one literal argument.
If several scopes are available, select one when prompted. The target
runs the command once with its own shell over the PuppyOne Cloud relay.
The CLI signs in separately from the desktop app. Running a command
requires confirmation on this computer (Zenity on Linux).";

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
            println!(
                "computer {}",
                option_env!("PUPPYONE_BUILD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
            );
            0
        }
        Some(action) => match run(action) {
            Ok(code) => code as i32,
            Err(reason) => {
                let _ = writeln!(io::stderr(), "computer: {reason}");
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
    if std::env::var_os(po_platform::platform::process::MANAGED_AGENT_ENV).is_some() {
        return Err("Managed agents must use the computer selected for this turn.".into());
    }
    if !AVAILABLE && !matches!(action, Action::Logout) {
        return Err("Remote computers are unavailable in this build.".into());
    }
    runtime().block_on(async {
        let mut session = account::Session::open().await?;
        let result = match session.authorize(action).await {
            Ok(Some(hosts)) => {
                let (mut out, mut err) = (io::stdout(), io::stderr());
                tokio::select! {
                    biased;
                    _ = session.revoked() => Err("Computer login ended. Any running command has an unknown outcome. Do not retry automatically.".into()),
                    result = commands::execute(&hosts, action, &mut out, &mut err, |details| {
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
#[path = "../../../tests/regression/hosts/integration/po_app/computer.rs"]
mod integration_tests;
