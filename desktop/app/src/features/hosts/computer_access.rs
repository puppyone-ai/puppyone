//! `OtherComputersSettings.tsx` as data: what Settings › Computer access
//! says of this computer's sharing and of the owner's other computers.
//! The page is behind `HOST_DEVICES_AVAILABLE`.
use super::link::HostStatus;
use crate::localization::{self, TimeUnit, t, tf};
use crate::workspace::hosts::remote::Device;

/// A folder this computer shares; `manageable` ones open their settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedRow {
    pub id: String,
    pub name: String,
    pub writable: bool,
    pub agent: bool,
    pub path: Option<std::path::PathBuf>,
    pub manageable: bool,
}

/// This computer's shared folders: as its host reports them, else as the
/// catalog lists this computer's active ones; `None` until either is known.
pub fn shared_rows(sharing: Option<&HostStatus>, mine: Option<&Device>) -> Option<Vec<SharedRow>> {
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
                    writable: f.writable,
                    agent: f.writable && f.execution.agent,
                    path: Some(f.root_path.clone()),
                    manageable: manageable(&f.folder_id),
                })
                .collect(),
        ),
        (None, Some(mine)) => Some(
            mine.folders
                .iter()
                .filter(|f| f.state == "active")
                .map(|f| SharedRow {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    writable: f.writable(),
                    agent: f.agent(),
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
    sharing: Option<&HostStatus>,
    this_device: Option<&str>,
) -> bool {
    rows.is_some_and(|r| r.is_empty())
        || (sharing.is_some_and(|s| s.state == "off") && this_device.is_none())
}

/// `SharingStatus`: the words under this computer's name.
pub fn sharing_status(sharing: Option<&HostStatus>, count: Option<usize>) -> String {
    let Some(sharing) = sharing else {
        return t("common.status.loading").into();
    };
    let key = match sharing.state.as_str() {
        "outdated" => "hosts.sharing.outdated",
        _ if sharing.paused => "hosts.sharing.paused",
        "off" => "hosts.settings.sharingOff",
        "connecting" => "hosts.sharing.connecting",
        "offline" => "hosts.sharing.reconnecting",
        _ => match count {
            Some(0) if sharing.registered.is_some() => {
                return format!("{} · {}", t("hosts.catalog.online"), t("hosts.paths.none"));
            }
            Some(0) => "hosts.settings.sharingOff",
            Some(count) => {
                return tf("hosts.settings.folderCount", &[("count", count.into())]);
            }
            None => "hosts.settings.sharingOn",
        },
    };
    t(key).into()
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
    let minutes = ((now - seen) as f64 / 60.).round() as i64;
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
#[path = "../../../../../tests/regression/hosts/unit/po_app/hosts/computer_access.rs"]
mod unit_tests;
