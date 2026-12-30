use po_client::{
    application::{
        apps,
        computers::remote_commands::{self, Scope},
    },
    server_access::{
        ServerError,
        connections::ServerConnections,
        execute::{
            Output,
            cli::{Listing, valid_command, write_list},
        },
    },
};
use std::io::{self, IsTerminal, Write};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Action<'a> {
    Help,
    Version,
    VersionJson,
    Skill,
    ManageSkill(super::skill::Mode),
    Login,
    Logout,
    Whoami {
        json: bool,
    },
    List {
        json: bool,
    },
    Inspect {
        computer: &'a str,
        json: bool,
    },
    App {
        computer: &'a str,
        action: apps::Action,
        id: Option<&'a str>,
        json: bool,
    },
    Execute {
        computer: &'a str,
        scope: Scope<'a>,
        script: &'a str,
    },
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty() && !value.starts_with('-') && !value.chars().any(char::is_control)
}
impl<'a> Action<'a> {
    pub(super) fn parse(args: &'a [String]) -> Option<Self> {
        let Some((first, rest)) = args.split_first() else {
            return Some(Self::Help);
        };
        let json = |args: &[String]| match args {
            [] => Some(false),
            [flag] if flag == "--json" => Some(true),
            _ => None,
        };
        match first.as_str() {
            "help" | "-h" | "--help" if rest.is_empty() => Some(Self::Help),
            "-V" | "--version" if rest.is_empty() => Some(Self::Version),
            "version" if matches!(rest, [flag] if flag == "--json") => Some(Self::VersionJson),
            "account"
                if matches!(
                    rest.first().map(String::as_str),
                    Some("login" | "logout" | "whoami")
                ) =>
            {
                Self::parse(rest)
            }
            "skill" if rest.is_empty() => Some(Self::Skill),
            "skill" if matches!(rest, [flag] if flag == "--help" || flag == "-h") => {
                Some(Self::Help)
            }
            "skill" => super::skill::Mode::parse(rest).map(Self::ManageSkill),
            "login" if rest.is_empty() => Some(Self::Login),
            "logout" if rest.is_empty() => Some(Self::Logout),
            "ls" => Some(Self::List { json: json(rest)? }),
            "whoami" => Some(Self::Whoami { json: json(rest)? }),
            _ => {
                let computer = first.strip_prefix('@').filter(|v| valid_name(v))?;
                let (op, params) = rest.split_first()?;
                match op.as_str() {
                    "inspect" => Some(Self::Inspect {
                        computer,
                        json: json(params)?,
                    }),
                    "app" => {
                        let (op, tail) = params.split_first()?;
                        let action = match op.as_str() {
                            "ls" => apps::Action::List,
                            "inspect" => apps::Action::Inspect,
                            "install" => apps::Action::Install,
                            "update" => apps::Action::Update,
                            "repair" => apps::Action::Repair,
                            "uninstall" => apps::Action::Uninstall,
                            _ => return None,
                        };
                        let (id, flags) = if action == apps::Action::List {
                            (None, tail)
                        } else {
                            let (id, flags) = tail.split_first()?;
                            if !apps::valid_id(id) {
                                return None;
                            }
                            (Some(id.as_str()), flags)
                        };
                        Some(Self::App {
                            computer,
                            action,
                            id,
                            json: json(flags)?,
                        })
                    }
                    "execute" => {
                        let (script, options) = params.split_last()?;
                        let scope = match options {
                            [] if script != "--scope" && script != "--folder" => Scope::Auto,
                            [key, val] if key == "--scope" && val == "computer" => Scope::Computer,
                            [key, val] if key == "--folder" && valid_name(val) => {
                                Scope::Folder(val)
                            }
                            _ => return None,
                        };
                        valid_command(script).then_some(Self::Execute {
                            computer,
                            scope,
                            script,
                        })
                    }
                    _ => None,
                }
            }
        }
    }
}

pub(super) fn inspect(
    row: &Listing,
    scopes: Option<&[remote_commands::Candidate<'_>]>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), String> {
    if json {
        let mut value = serde_json::to_value(row).map_err(|e| e.to_string())?;
        if let Some(scopes) = scopes {
            value["execute"] = serde_json::json!({"scopes":scopes});
        }
        writeln!(out, "{value}").map_err(|e| e.to_string())?;
    } else {
        write_list(std::slice::from_ref(row), false, out)?;
        if let Some(choices) = scopes {
            if choices.is_empty() {
                writeln!(out, "No available command scopes.").map_err(|e| e.to_string())?;
            }
            for choice in choices {
                writeln!(out, "  {}", choice.label()).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

// Project choice stays on the initiating computer, outside the SSH command.
// Never take a default or read a choice from piped data.
fn choose_project(labels: &[String], err: &mut impl Write) -> Option<usize> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return None;
    }
    for (i, label) in labels.iter().enumerate() {
        writeln!(err, "  {}  {label}", i + 1).ok()?;
    }
    write!(err, "Choose a scope (Enter to cancel): ").ok()?;
    err.flush().ok()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).ok()?;
    line.trim().parse::<usize>().ok()?.checked_sub(1)
}

const UNKNOWN: &str = "outcome_unknown: Command outcome unknown. Do not retry automatically.";

fn failure(error: ServerError) -> String {
    if error.outcome_unknown {
        UNKNOWN.to_owned()
    } else {
        format!("{}: Server request failed.", error.code)
    }
}

pub(super) async fn execute(
    servers: &ServerConnections,
    action: Action<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<u32, String> {
    // Opt-in timings contain no target, identity, arguments, or output.
    let trace = matches!(action, Action::Execute { .. })
        && std::env::var("PUPPYONE_CLI_TIMINGS").as_deref() == Ok("1");
    let start = std::time::Instant::now();
    let devices = remote_commands::directory(servers).await.map_err(failure)?;
    let directory_ms = start.elapsed().as_millis();
    if let Action::List { json } = action {
        let rows = devices.iter().map(Listing::device).collect::<Vec<_>>();
        write_list(&rows, json, out)?;
        return Ok(0);
    }
    if let Action::Inspect { computer, json } = action {
        let d = remote_commands::resolve(&devices, computer)?;
        inspect(
            &Listing::device(d),
            Some(&remote_commands::candidates(d)),
            json,
            out,
        )?;
        return Ok(0);
    }
    if let Action::App {
        computer,
        action,
        id,
        json,
    } = action
    {
        let request = apps::Request {
            action,
            id: id.map(str::to_owned),
        };
        let result = apps::request(servers, &devices, computer, &request)
            .await
            .map_err(failure)?;
        let data = if json {
            serde_json::to_string(&result)
        } else {
            serde_json::to_string_pretty(&result)
        }
        .map_err(|e| e.to_string())?;
        writeln!(out, "{data}").map_err(|e| e.to_string())?;
        return Ok(0);
    }
    let Action::Execute {
        computer,
        scope,
        script,
    } = action
    else {
        return Err("Expected a computer command.".into());
    };
    let selected = remote_commands::select(&devices, computer, scope, |labels| {
        choose_project(labels, err)
    })?;
    let details = format!(
        "Run this command once?\n\nComputer  {:?} ({})\nScope  {}\nCommand  {script:?}",
        selected.device.name,
        selected.device.id,
        selected.scope.label()
    );
    if details.len() > 1024 {
        return Err("Command is too long to review safely.".into());
    }
    if !confirm(&details) {
        return Err("approval_denied: Command not approved or confirmation unavailable.".into());
    }
    let dispatch = std::time::Instant::now();
    let mut command = selected.execute(servers, script).await.map_err(failure)?;
    let dispatch_ms = dispatch.elapsed().as_millis();
    let receive = std::time::Instant::now();
    loop {
        match command.next_output().await.map_err(|_| UNKNOWN)? {
            Output::Stdout(bytes) => out.write_all(&bytes).and_then(|_| out.flush()),
            Output::Stderr(bytes) => err.write_all(&bytes).and_then(|_| err.flush()),
            Output::Exit(code) => {
                if trace {
                    let _=writeln!(err,"puppyone timings directory_ms={directory_ms} dispatch_ms={dispatch_ms} receive_ms={}",receive.elapsed().as_millis());
                }
                return Ok(code);
            },
        }
        .map_err(|_| UNKNOWN)?;
    }
}
