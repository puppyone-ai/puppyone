//! Permissions are per folder. Online status belongs to the computer.
use super::server_connection::LocalServerStatus;
use crate::localization::{self, TimeUnit, t, tf};
use po_client::{server_access::access::FolderAccess, application::computers::Device};

pub(crate) fn this_machine_label() -> &'static str {
    let os = crate::platform::conventions::Conventions::current().os;
    t(if os == crate::platform::os::Os::Macos {
        "puppytwo.machine.thisMac"
    } else {
        "puppytwo.machine.thisComputer"
    })
}

/// Text inserted after @ in chat and shown in Computer access examples.
pub fn mention_alias(name: &str) -> String {
    let alias = name
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if alias.is_empty() || alias.len() > 256 {
        "Computer".into()
    } else {
        alias
    }
}

/// A folder this computer shares; `manageable` ones open their settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedRow {
    pub id: String,
    pub name: String,
    pub access: FolderAccess,
    pub path: Option<std::path::PathBuf>,
    pub manageable: bool,
}

/// This computer's shared folders: as its Server reports them, else as the
/// catalog lists this computer's active ones; `None` until either is known.
pub fn shared_rows(sharing: Option<&LocalServerStatus>, mine: Option<&Device>) -> Option<Vec<SharedRow>> {
    let manageable = |id: &str| {
        mine.is_some_and(|d| d.folders.iter().any(|f| f.id == id && f.state == "active"))
    };
    match (sharing, mine) {
        (Some(sharing), _) => Some(
            sharing
                .folders
                .iter()
                .map(|f| SharedRow {
                    id: f.folder_id.clone(),
                    name: f.name.clone(),
                    access: FolderAccess {
                        read: true,
                        write: f.writable,
                        execution: if f.writable {
                            f.execution
                        } else {
                            Default::default()
                        },
                    },
                    path: Some(f.root_path.clone()),
                    manageable: manageable(&f.folder_id),
                })
                .collect(),
        ),
        (None, Some(mine)) => Some(
            mine.folders
                .iter()
                .filter(|f| f.state == "active" && f.access().read)
                .map(|f| SharedRow {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    access: f.access(),
                    path: None,
                    manageable: manageable(&f.id),
                })
                .collect(),
        ),
        (None, None) => None,
    }
}

/// `noFolders`: nothing shared, or sharing off on a computer not yet known.
pub fn no_folders(
    rows: Option<&[SharedRow]>,
    sharing: Option<&LocalServerStatus>,
    this_device: Option<&str>,
) -> bool {
    rows.is_some_and(|r| r.is_empty())
        || (sharing.is_some_and(|s| s.state == "off") && this_device.is_none())
}

/// A screen-only computer can be online even with no folders.
pub fn connection_status(sharing: Option<&LocalServerStatus>) -> &'static str {
    let Some(status) = sharing else {
        return t("common.status.loading");
    };
    t(match status.state.as_str() {
        "outdated" => "hosts.sharing.outdated",
        _ if status.paused => "hosts.sharing.paused",
        "off" => "hosts.settings.accessOff",
        "connecting" => "hosts.sharing.connecting",
        "offline" => "hosts.sharing.reconnecting",
        "online" => "hosts.settings.accessOn",
        _ => "hosts.settings.statusUnavailable",
    })
}

/// Count grants separately. With mixed permissions a count in parentheses
/// tells how many of the listed folders allow that operation.
pub fn permission_labels(folders: impl IntoIterator<Item = FolderAccess>) -> String {
    let mut counts = [0usize; 4];
    let mut total = 0;
    for folder in folders.into_iter().filter(|f| f.read) {
        total += 1;
        let run = folder.execution;
        for (n, granted) in counts
            .iter_mut()
            .zip([folder.write, run.agent, run.terminal, run.git])
        {
            *n += usize::from(folder.write && granted);
        }
    }
    if total == 0 {
        return String::new();
    }
    if counts[0] == 0 {
        return t("hosts.catalog.readOnly").into();
    }
    [
        "hosts.catalog.editable",
        "hosts.tools.agent",
        "hosts.tools.terminal",
        "settings.sidebar.git",
    ]
    .into_iter()
    .zip(counts)
    .filter(|(_, count)| *count != 0)
    .map(|(key, count)| {
        let label = t(key);
        if count == total {
            label.to_owned()
        } else {
            format!("{label} ({count})")
        }
    })
    .collect::<Vec<_>>()
    .join(" · ")
}

/// `ComputerPresence`: online, or when it was last seen (`now` in seconds).
pub fn presence(online: bool, last_seen_at: Option<&str>, now: i64) -> String {
    if online {
        return t("hosts.catalog.online").into();
    }
    let Some(seen) = last_seen_at
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.timestamp())
    else {
        return t("hosts.catalog.offline").into();
    };
    let minutes = (now.saturating_sub(seen).max(0) as f64 / 60.).round() as i64;
    let time = if minutes.abs() < 60 {
        if minutes == 0 {
            localization::relative_now().to_owned()
        } else {
            localization::relative_past(minutes, TimeUnit::Minute)
        }
    } else {
        let hours = (minutes as f64 / 60.).round() as i64;
        if hours.abs() < 48 {
            localization::relative_past(hours, TimeUnit::Hour)
        } else {
            match (hours as f64 / 24.).round() as i64 {
                1 => localization::relative_day(-1),
                days => localization::relative_past(days, TimeUnit::Day),
            }
        }
    };
    tf("hosts.catalog.lastSeen", &[("time", time.into())])
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_app/computers/computer_access.rs"]
mod unit_tests;
