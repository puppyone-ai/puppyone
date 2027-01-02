use super::parser::{Action, Filter};
use base64::{Engine, engine::general_purpose::STANDARD};
use po_client::{
    application::{apps, computers::remote_commands},
    server_access::{
        ServerError,
        apps::managed::{Listing, Managed, write_list},
        connections::ServerConnections,
    },
};
use std::io::{self, Write};

fn failure(e: ServerError) -> String {
    if e.outcome_unknown || e.code == "outcome_unknown" {
        "outcome_unknown: Check the target before another request. Do not retry automatically."
            .into()
    } else {
        match e.code.as_ref() {
            "approval_required" => concat!(
                "approval_required: Review the request on the target in Settings → Computers. ",
                "Nothing ran. Wait for explicit approval before retrying."
            )
            .into(),
            "permission_denied" => concat!(
                "permission_denied: The target does not allow this operation. ",
                "Do not bypass the denial."
            )
            .into(),
            _ => format!("{}: Apps request failed.", e.code),
        }
    }
}
fn list(
    mut rows: Vec<Listing>,
    filter: Filter<'_>,
    json: bool,
    out: &mut impl Write,
) -> Result<u32, String> {
    rows.retain(|r| {
        (!filter.online || r.status == "online" || r.status == "selected")
            && filter.kind.is_none_or(|k| k == r.kind)
            && filter.os.is_none_or(|os| os.eq_ignore_ascii_case(&r.os))
    });
    write_list(&rows, json, out)?;
    Ok(0)
}
fn inspect(row: &Listing, json: bool, out: &mut impl Write) -> Result<u32, String> {
    if json {
        let mut data = serde_json::to_value(row).map_err(|e| e.to_string())?;
        if let Some(devices) = &row.attachments {
            data["resources"] = serde_json::json!({"devices":devices})
        }
        writeln!(out, "{data}").map_err(|e| e.to_string())?;
    } else {
        write_list(std::slice::from_ref(row), false, out)?;
    }
    Ok(0)
}
fn review(action: &Action<'_>, id: &str, confirm: impl FnOnce(&str) -> bool) -> Result<(), String> {
    if let Action::Run {
        computer, request, ..
    } = action
        && request.id == "execute"
    {
        let details = format!(
            "Run the high-privilege Execute App once?\nComputer {computer:?} ({id})\nCommand {:?}\nDirectory {:?}\nInteractive {}  PTY {}  Background {}\nEnvironment keys {:?}",
            request.args,
            request.workdir,
            request.interactive,
            request.tty,
            request.detach,
            request.env.keys()
        );
        if details.len() > 1024 || !confirm(&details) {
            return Err("approval_denied: Execute was not approved.".into());
        }
    }
    Ok(())
}
pub(super) async fn execute(
    servers: &ServerConnections,
    action: Action<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<u32, String> {
    let action = action.normalize()?;
    let devices = servers.catalog().await.map_err(failure)?;
    if let Action::List { json, filter } = action {
        let rows = devices.iter().map(Listing::device).collect();
        return list(rows, filter, json, out);
    }
    let computer = action.target().ok_or("invalid_request: Missing target.")?;
    let device = remote_commands::resolve(&devices, computer)?;
    if let Action::Inspect { json, .. } = action {
        return inspect(&Listing::device(device), json, out);
    }
    review(&action, &device.id, confirm)?;
    let session = apps::connect(servers, &devices, computer)
        .await
        .map_err(failure)?;
    dispatch(session, action, out, err).await
}

pub(super) async fn managed(ctx: Managed, action: Action<'_>) -> Result<u32, String> {
    let mut out = io::stdout();
    match action {
        Action::List { filter, json } => list(ctx.list().await?, filter, json, &mut out),
        Action::Inspect { computer, json } => {
            inspect(&ctx.inspect(computer).await?, json, &mut out)
        }
        Action::Execute {
            scope: remote_commands::Scope::Computer | remote_commands::Scope::Folder(_),
            ..
        } => Err("not_allowed: Chat cannot change scope.".into()),
        action => {
            let action = action.normalize()?;
            let name = action
                .target()
                .ok_or("not_allowed: Account commands are unavailable in Chat.")?;
            dispatch(ctx.apps(name).await?, action, &mut out, &mut io::stderr()).await
        }
    }
}

pub(super) async fn local(action: Action<'_>) -> Result<u32, String> {
    let action = action.normalize()?;
    review(
        &action,
        "local",
        po_platform::platform::desktop::confirm_computer_command,
    )?;
    let session = apps::local().await.map_err(failure)?;
    if let Action::Inspect { json, .. } = action {
        let row = Listing {
            name: "local".into(),
            os: std::env::consts::OS.into(),
            status: "online".into(),
            id: Some("local".into()),
            kind: "local".into(),
            attachments: None,
        };
        return inspect(&row, json, &mut io::stdout());
    }
    dispatch(session, action, &mut io::stdout(), &mut io::stderr()).await
}

struct Capture(Vec<u8>);
impl Write for Capture {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.0.len() + b.len() > 4 * 1024 * 1024 {
            return Err(io::Error::other("Use raw streams for large output"));
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn dispatch(
    session: apps::Session,
    action: Action<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<u32, String> {
    if let Action::Run { request, json, .. } = action {
        if !json || request.detach {
            return session
                .run(*request, tokio::io::stdin(), out, err)
                .await
                .map_err(failure);
        }
        let (mut stdout, mut stderr) = (Capture(vec![]), Capture(vec![]));
        let code = session
            .run(*request, tokio::io::stdin(), &mut stdout, &mut stderr)
            .await
            .map_err(failure)?;
        let result = serde_json::json!({"exit_code":code,"stdout_base64":STANDARD.encode(stdout.0),"stderr_base64":STANDARD.encode(stderr.0)});
        writeln!(out, "{result}").map_err(|e| e.to_string())?;
        return Ok(code);
    }
    let Action::App {
        action,
        id,
        json,
        filter,
        ..
    } = action
    else {
        return Err("invalid_request: Expected Apps request.".into());
    };
    let request = apps::Request {
        action,
        id: id.map(str::to_owned),
    };
    let mut result = session.request(&request).await.map_err(failure)?;
    match &mut result {
        apps::Response::List(rows) => rows.retain(|row| {
            (!filter.enabled || row.enabled)
                && (!filter.available || row.callable)
                && (!filter.updates || row.update_available)
                && filter
                    .kind
                    .is_none_or(|k| (k == "system") == (row.origin == apps::Origin::System))
        }),
        apps::Response::Guide { skill, .. } if !json => {
            writeln!(out, "{skill}").map_err(|e| e.to_string())?;
            return Ok(0);
        }
        apps::Response::Description { operations, .. } if filter.operation.is_some() => {
            operations.retain(|op| Some(op.as_str()) == filter.operation);
            if operations.is_empty() {
                return Err("unsupported_operation: No such declared operation.".into());
            }
        }
        _ => {}
    }
    let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
    if let apps::Response::Inspect(app) = &result {
        value["installation"] = if app.version.is_some() {
            "installed"
        } else {
            "not_installed"
        }
        .into();
        value["health"] = if app.version.is_none() {
            "unknown"
        } else if app.healthy {
            "healthy"
        } else {
            "broken"
        }
        .into();
        value["runtime"] = "on_demand".into();
    }
    let data = if json {
        serde_json::to_string(&value)
    } else {
        serde_json::to_string_pretty(&value)
    }
    .map_err(|e| e.to_string())?;
    writeln!(out, "{data}").map_err(|e| e.to_string())?;
    Ok(0)
}
