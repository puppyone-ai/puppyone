use po_workspace::workspace::hosts::{
    computer::{Output, Target},
    lines::HostError,
    remote::{Device, Hosts},
};
use std::io::Write;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Action<'a> {
    Help,
    Version,
    Login,
    Logout,
    List,
    Exec {
        computer: &'a str,
        folder: Option<&'a str>,
        argv: &'a [String],
    },
}

impl<'a> Action<'a> {
    pub(super) fn parse(args: &'a [String]) -> Option<Self> {
        match args {
            [] => Some(Self::Help),
            [op] => match op.as_str() {
                "help" | "-h" | "--help" => Some(Self::Help),
                "-V" | "--version" => Some(Self::Version),
                "login" => Some(Self::Login),
                "logout" => Some(Self::Logout),
                "list" => Some(Self::List),
                _ => None,
            },
            [op, computer, rest @ ..] if op == "exec" && !computer.trim().is_empty() => {
                let (folder, rest) = match rest {
                    [flag, value, tail @ ..] if flag == "--folder" && !value.trim().is_empty() => {
                        (Some(value.as_str()), tail)
                    }
                    _ => (None, rest),
                };
                let [separator, argv @ ..] = rest else {
                    return None;
                };
                (separator == "--" && argv.first().is_some_and(|v| !v.is_empty())).then_some(
                    Self::Exec {
                        computer,
                        folder,
                        argv,
                    },
                )
            }
            _ => None,
        }
    }
}

fn personal(d: &Device) -> bool {
    d.managed_by.is_none() && !d.id.starts_with("vm:")
}

fn matches(value: &str, id: &str, name: &str) -> bool {
    // Treat UUIDs as IDs even when another entry uses one as its display name.
    if uuid::Uuid::try_parse(value).is_ok() {
        id.eq_ignore_ascii_case(value)
    } else {
        value == name
    }
}

pub(super) struct Selection {
    target: Target,
    computer: String,
    folder: String,
}

pub(super) fn select(
    devices: &[Device],
    computer: &str,
    folder: Option<&str>,
) -> Result<Selection, &'static str> {
    let mut devices = devices
        .iter()
        .filter(|d| personal(d) && matches(computer, &d.id, &d.name));
    let device = devices
        .next()
        .ok_or("Unknown personal computer. Run 'computer list'.")?;
    if devices.next().is_some() {
        return Err("Multiple computers have that name. Specify the computer ID.");
    }
    if !device.online || device.state != "active" {
        return Err("The selected computer is offline or paused.");
    }
    let mut folders = device.folders.iter().filter(|f| match folder {
        Some(key) => matches(key, &f.id, &f.name),
        None => Target::resolve(device, &f.id).is_some(),
    });
    let first = folders
        .next()
        .ok_or("No matching folder with Shell access.")?;
    if folders.next().is_some() {
        return Err("Multiple folders match. Specify --folder with the folder ID.");
    }
    Ok(Selection {
        target: Target::resolve(device, &first.id)
            .ok_or("Shell access is unavailable for the selected folder.")?,
        computer: format!("{:?} ({})", device.name, device.id),
        folder: format!("{:?} ({})", first.name, first.id),
    })
}

const UNKNOWN: &str = "Command outcome unknown. Do not retry automatically.";

fn failure(error: HostError) -> String {
    if error.outcome_unknown {
        UNKNOWN.to_owned()
    } else {
        format!("Host request failed ({})", error.code)
    }
}

pub(super) async fn execute(
    hosts: &Hosts,
    action: Action<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<u32, String> {
    let devices = hosts.catalog().await.map_err(failure)?;
    if action == Action::List {
        // Quote labels so a remote name cannot inject terminal control sequences.
        for device in devices.iter().filter(|d| personal(d)) {
            let status = if device.state != "active" {
                "paused"
            } else if device.online {
                "online"
            } else {
                "offline"
            };
            writeln!(out, "{}  {status:<7}  {:?}", device.id, device.name)
                .map_err(|e| e.to_string())?;
            for folder in device
                .shared_paths()
                .filter(|f| !f.is_home && f.access().execution.terminal)
            {
                writeln!(out, "  --folder {}  {:?}", folder.id, folder.name)
                    .map_err(|e| e.to_string())?;
            }
        }
        return Ok(0);
    }
    let Action::Exec {
        computer,
        folder,
        argv,
    } = action
    else {
        return Err("Expected list or exec.".into());
    };
    let selected = select(&devices, computer, folder)?;
    let details = format!(
        "Run this command once?\n\nComputer  {}\nFolder  {}\nArguments  {argv:?}",
        selected.computer, selected.folder
    );
    if details.len() > 1024 {
        return Err("Command is too long to review safely.".into());
    }
    if !confirm(&details) {
        return Err("Command not approved or confirmation unavailable.".into());
    }
    let mut command = hosts
        .computer_exec(&selected.target, argv)
        .await
        .map_err(failure)?;
    loop {
        match command.next_output().await.map_err(|_| UNKNOWN)? {
            Output::Stdout(bytes) => out.write_all(&bytes).and_then(|_| out.flush()),
            Output::Stderr(bytes) => err.write_all(&bytes).and_then(|_| err.flush()),
            Output::Exit(code) => return Ok(code),
        }
        .map_err(|_| UNKNOWN)?;
    }
}
