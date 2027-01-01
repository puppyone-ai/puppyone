//! Read-only location beside a conversation title. Never parse a peer's
//! Windows path using the viewer's POSIX Path implementation, or vice versa.
use super::*;
use crate::app::sessions::Machine;
use crate::features::agent_bench::PaneLocation;
use crate::ui::components::ComputerIdentity;

pub(super) fn display_segments(path: &str, cloud: bool) -> Vec<String> {
    let mut parts: Vec<_> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let skip = match parts.as_slice() {
        ["~" | "Volumes", ..] => 1,
        ["workspace", ..] if cloud => 1,
        ["Users" | "home", _, ..] => 2,
        [drive, users, _, ..] if drive.ends_with(':') && users.eq_ignore_ascii_case("users") => 3,
        _ => 0,
    };
    parts.drain(..skip);
    if parts.len() > 3 {
        parts.drain(..parts.len() - 2);
        parts.insert(0, "…");
    }
    parts.into_iter().map(str::to_owned).collect()
}

impl AgentBenchLauncher {
    pub(super) fn location_for_tab(&self, tab: Id, cx: &App) -> Option<PaneLocation> {
        let binding = self.sessions.as_ref()?.upgrade()?;
        let sessions = binding.read(cx);
        let session = sessions.visible_session_for_tab(tab)?;
        let (identity, machine, path, segments) = match sessions.active_machine() {
            Machine::Remote(device) => {
                let folder = session.remote_folder.as_deref()?;
                let catalog = crate::features::computers::current(cx)?;
                let host = catalog.other_device(&device)?;
                let share = host.shared_paths().find(|p| p.id == folder)?;
                let name = catalog.device_label(host);
                let path = catalog.path_hint(&device, folder);
                let segments = if share.is_home {
                    Vec::new()
                } else {
                    path.as_deref()
                        .map(|p| display_segments(p, false))
                        .unwrap_or_else(|| vec![host.path_label(share)])
                };
                let identity = crate::app::agent_sidebar::peer_identity(&host.platform, &name);
                (identity, name, path, segments)
            }
            Machine::Local => {
                let identity = sessions
                    .library()
                    .resolve_computer_identities(&[])
                    .remove("local")
                    .unwrap_or_else(ComputerIdentity::local_default);
                let name = identity
                    .name
                    .clone()
                    .unwrap_or_else(|| super::place::this_machine_label().into());
                let home = crate::platform::paths::home_dir();
                let folder = session.folder.as_deref().unwrap_or(&home);
                let path = folder.to_string_lossy().into_owned();
                let segments = match folder.strip_prefix(&home) {
                    Ok(relative) => display_segments(&format!("~/{}", relative.display()), false),
                    Err(_) => display_segments(&path, false),
                };
                (identity, name, Some(path), segments)
            }
            Machine::Cloud(id) => {
                let identity = sessions
                    .library()
                    .resolve_computer_identities(&[&id])
                    .remove(&id)
                    .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(&id));
                let name = identity
                    .name
                    .clone()
                    .or_else(|| {
                        self.cloud_catalog
                            .as_ref()?
                            .read(cx)
                            .projects()
                            .iter()
                            .find(|e| e.id == id)
                            .map(|e| e.name.clone())
                    })
                    .unwrap_or_else(|| crate::localization::t("cloud.home.location.cloud").into());
                let path = session
                    .folder
                    .as_deref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|p| p.starts_with("/workspace/"))
                    .unwrap_or_else(|| "/workspace".into());
                let segments = display_segments(&path, true);
                (identity, name, Some(path), segments)
            }
        };
        Some(PaneLocation {
            identity,
            machine,
            segments,
            path,
            opens: self
                .preferences
                .as_ref()
                .is_some_and(|store| store.read(cx).state.experimental.sidebar_computers),
        })
    }
}
