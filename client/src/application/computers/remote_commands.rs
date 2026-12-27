//! Personal command use cases. Presentation selects a candidate, never supplies a grant.
use super::Device;
use crate::server_access::{
    ServerError,
    connections::ServerConnections,
    execute::{Command, Target},
};

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum Scope<'a> {
    #[default]
    Auto,
    Computer,
    Folder(&'a str),
}

fn matches(value: &str, id: &str, name: &str) -> bool {
    if uuid::Uuid::try_parse(value).is_ok() {
        id.eq_ignore_ascii_case(value)
    } else {
        value == name
    }
}

fn personal(device: &Device) -> bool {
    device.managed_by.is_none() && !device.id.starts_with("vm:")
}

pub fn resolve<'a>(devices: &'a [Device], computer: &str) -> Result<&'a Device, &'static str> {
    let mut candidates = devices.iter().filter(|d| matches(computer, &d.id, &d.name));
    let device = candidates
        .next()
        .ok_or("computer_not_found: Check the computer name or ID.")?;
    if candidates.next().is_some() {
        return Err("computer_ambiguous: Specify the computer ID.");
    }
    if !personal(device) {
        return Err("wrong_target: Only personal computers support this operation.");
    }
    Ok(device)
}

/// No registration, credential or command grant is serialized.
#[derive(serde::Serialize)]
pub struct Candidate<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    shell: String,
    #[serde(skip)]
    target: Target,
}

impl Candidate<'_> {
    pub fn label(&self) -> String {
        match (self.folder, self.id) {
            (Some(name), Some(id)) => format!("{name:?} ({id}) · {}", self.shell),
            _ => format!("Entire computer (as the signed-in user) · {}", self.shell),
        }
    }
}

pub fn candidates(device: &Device) -> Vec<Candidate<'_>> {
    let mut choices = vec![];
    for f in &device.folders {
        if let Some(target) = Target::resolve(device, &f.id) {
            choices.push(Candidate {
                kind: "folder",
                folder: Some(&f.name),
                id: Some(&f.id),
                shell: target.shell_name(),
                target,
            });
        }
    }
    if let Some(target) = Target::device(device) {
        choices.push(Candidate {
            kind: "computer",
            folder: None,
            id: None,
            shell: target.shell_name(),
            target,
        });
    }
    choices
}

pub struct Selection<'a> {
    pub device: &'a Device,
    pub scope: Candidate<'a>,
}

impl Selection<'_> {
    pub async fn execute(
        self,
        servers: &ServerConnections,
        script: &str,
    ) -> Result<Command, ServerError> {
        servers
            .execute_client(&self.scope.target)
            .execute(script)
            .await
    }
}

pub async fn directory(servers: &ServerConnections) -> Result<Vec<Device>, ServerError> {
    let mut devices = servers.catalog().await?;
    devices.retain(personal);
    Ok(devices)
}

pub fn select<'a>(
    devices: &'a [Device],
    computer: &str,
    requested: Scope<'_>,
    choose: impl FnOnce(&[String]) -> Option<usize>,
) -> Result<Selection<'a>, &'static str> {
    let device = resolve(devices, computer)?;
    if device.paused() {
        return Err("computer_paused: Remote access is paused.");
    }
    if !device.online || device.state != "active" {
        return Err("computer_offline: The computer is offline.");
    }
    if let Scope::Folder(value) = requested {
        if device
            .folders
            .iter()
            .filter(|f| matches(value, &f.id, &f.name))
            .count()
            > 1
        {
            return Err("folder_ambiguous: Specify the folder ID.");
        }
    }
    let choices: Vec<_> = candidates(device)
        .into_iter()
        .filter(|c| match requested {
            Scope::Auto => true,
            Scope::Computer => c.folder.is_none(),
            Scope::Folder(value) => {
                c.id.zip(c.folder)
                    .is_some_and(|(id, name)| matches(value, id, name))
            }
        })
        .collect();
    let index = match choices.len() {
        0 => return Err("permission_denied: No command access in the requested scope."),
        1 => 0,
        _ => choose(&choices.iter().map(Candidate::label).collect::<Vec<_>>()).ok_or(
            "scope_required: Specify --folder NAME_OR_ID or --scope computer. No command was sent.",
        )?,
    };
    Ok(Selection {
        device,
        scope: choices
            .into_iter()
            .nth(index)
            .ok_or("Invalid scope selection.")?,
    })
}
