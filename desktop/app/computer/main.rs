//! Terminal client shipped beside Desktop. No UI, Host bootstrap or incoming Host requests.
mod account;
mod commands;

use commands::Action;
use po_workspace::workspace::hosts::{AVAILABLE, remote::runtime};
use std::io::{self, Write};

const HELP: &str = "PuppyOne Computer CLI

  computer login
  computer logout
  computer list
  computer exec COMPUTER [--folder FOLDER] -- PROGRAM [ARG...]

Use an exact name or ID from 'computer list'. If several folders allow
commands, select one with --folder. Each command runs once on that Host.
The CLI signs in separately from the desktop app.";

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
    if !AVAILABLE && !matches!(action, Action::Logout) {
        return Err("Remote computers are unavailable in this build.".into());
    }
    let session = account::Session::open()?;
    runtime().block_on(async {
        let result = match session.authorize(action).await {
            Ok(Some(hosts)) => {
                commands::execute(&hosts, action, &mut io::stdout(), &mut io::stderr()).await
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
