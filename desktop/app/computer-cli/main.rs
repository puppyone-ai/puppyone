//! Terminal client shipped beside Desktop. No Server bootstrap or incoming Server requests.
mod account;
mod commands;

use commands::Action;
use po_client::server_access::{AVAILABLE, connections::runtime, execute::cli};
use std::io::{self, Write};

const HELP: &str = "PuppyOne Computer CLI

  computer login
  computer logout
  computer ls [--json]
  computer execute COMPUTER 'COMMAND'

Quote COMMAND as one literal argument. The target runs it once in its own
shell over the PuppyOne Cloud relay.

Chat uses only selected aliases from computer ls. Login and logout are
unavailable in Chat. Personal terminals sign in separately from Desktop.
Use an exact personal computer name or ID, choose a scope if prompted,
and confirm each command on this computer (Zenity on Linux).";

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
                Action::Execute { computer, script } => {
                    context
                        .execute(computer, script, &mut out, &mut io::stderr())
                        .await
                }
                _ => Err("Sign-in and sign-out are unavailable in a managed chat.".into()),
            }
        });
    }
    if !AVAILABLE && !matches!(action, Action::Logout) {
        return Err("Remote computers are unavailable in this build.".into());
    }
    runtime().block_on(async {
        let mut session = account::Session::open().await?;
        let result = match session.authorize(action).await {
            Ok(Some(servers)) => {
                let (mut out, mut err) = (io::stdout(), io::stderr());
                tokio::select! {
                    biased;
                    _ = session.revoked() => Err("Computer login ended. Any running command has an unknown outcome. Do not retry automatically.".into()),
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
#[path = "../../../tests/regression/computers/integration/po_app/computer.rs"]
mod integration_tests;
