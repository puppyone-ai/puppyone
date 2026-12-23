use po_workspace::workspace::hosts::{
    computer::{Output, Target, cli::parse_bash},
    lines::HostError,
    remote::{Device, Hosts},
};
use std::io::{self, IsTerminal, Write};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Action<'a> {
    Help,
    Version,
    Login,
    Logout,
    Bash { computer: &'a str, script: &'a str },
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
                _ => None,
            },
            _ => parse_bash(args).map(|(computer, script)| Self::Bash { computer, script }),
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
    choose: impl FnOnce(&[String]) -> Option<usize>,
) -> Result<Selection, &'static str> {
    let mut devices = devices
        .iter()
        .filter(|d| personal(d) && matches(computer, &d.id, &d.name));
    let device = devices
        .next()
        .ok_or("Unknown personal computer. Check the device name in PuppyOne.")?;
    if devices.next().is_some() {
        return Err("Multiple computers have that name. Specify the computer ID.");
    }
    if !device.online || device.state != "active" {
        return Err("The selected computer is offline or paused.");
    }
    let choices: Vec<_> = device
        .folders
        .iter()
        .filter_map(|folder| {
            let target = Target::resolve(device, &folder.id)?;
            Some((target, format!("{:?} ({})", folder.name, folder.id)))
        })
        .collect();
    let index = match choices.len() {
        0 => return Err("No project allows Bash on this computer. Home is not a command target."),
        1 => 0,
        _ => choose(
            &choices
                .iter()
                .map(|(_, label)| label.clone())
                .collect::<Vec<_>>(),
        )
        .ok_or("Select a project in an interactive terminal. No command was sent.")?,
    };
    let (target, folder) = choices
        .into_iter()
        .nth(index)
        .ok_or("Invalid project selection.")?;
    Ok(Selection {
        target,
        computer: format!("{:?} ({})", device.name, device.id),
        folder,
    })
}

// Project choice stays on the initiating computer, outside the Bash script.
// Never take a default or read a choice from piped data.
fn choose_project(labels: &[String], err: &mut impl Write) -> Option<usize> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return None;
    }
    for (i, label) in labels.iter().enumerate() {
        writeln!(err, "  {}  {label}", i + 1).ok()?;
    }
    write!(err, "Choose a project (Enter to cancel): ").ok()?;
    err.flush().ok()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).ok()?;
    line.trim().parse::<usize>().ok()?.checked_sub(1)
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
    let Action::Bash { computer, script } = action else {
        return Err("Expected a Bash script.".into());
    };
    let selected = select(&devices, computer, |labels| choose_project(labels, err))?;
    let details = format!(
        "Run this command once?\n\nComputer  {}\nFolder  {}\nBash  {script:?}",
        selected.computer, selected.folder
    );
    if details.len() > 1024 {
        return Err("Command is too long to review safely.".into());
    }
    if !confirm(&details) {
        return Err("Command not approved or confirmation unavailable.".into());
    }
    let mut command = hosts
        .computer_bash(&selected.target, script)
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
