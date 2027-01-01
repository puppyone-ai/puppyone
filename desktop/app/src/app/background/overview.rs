//! What the system menu lists: the chats that want the user or are at work,
//! and the computers. Windows know it from their sidebars. With every window
//! closed the computer directory and the status feed still do.
use super::super::{
    Shell, cloud_authority, right_sidebar,
    sessions::{Machine, Mark},
    windows,
};
use crate::{
    features::{cloud, computers, flags},
    localization::t as tr,
};
use gpui::*;
use po_client::application::computers::session_status::RemoteStatusStore;

/// A conversation, as every window and the status feed name it. Each window
/// keeps cards of its own for the same one.
pub(in crate::app) type Thread = (Machine, String);

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Chat {
    pub card: String,
    pub machine: Machine,
    /// None until its first message reached the Agent.
    pub thread: Option<String>,
    pub title: String,
    /// Its computer's name.
    pub place: String,
    /// Its Agent's `iconKey`.
    pub agent: Option<String>,
    pub mark: Mark,
    pub updated_at_ms: i64,
}

impl Chat {
    pub(super) fn id(&self) -> Option<Thread> {
        Some((self.machine.clone(), self.thread.clone()?))
    }

    fn same(&self, other: &Self) -> bool {
        self.card == other.card || self.id().is_some_and(|id| other.id() == Some(id))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Device {
    pub key: String,
    pub machine: Machine,
    pub name: String,
    /// `darwin`, `win32` or `linux`, as the computer reported it.
    pub system: Option<String>,
    /// Why it cannot be used now, or what using it does first (wake it).
    pub note: Option<&'static str>,
    pub reachable: bool,
    pub chat: bool,
    pub screen: bool,
    pub files: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::app) struct Overview {
    pub chats: Vec<Chat>,
    pub devices: Vec<Device>,
    pub phone: bool,
}

/// What the windows say, the front one first. None until one of them has read
/// its chats: an empty list then would only mean "not known yet".
pub(in crate::app) fn from_windows(cx: &App) -> Option<Overview> {
    let mut known = windows::projects(cx)
        .into_iter()
        .filter_map(|(_, shell)| of_window(shell.read(cx), cx));
    let mut overview = known.next()?;
    for other in known {
        merge(&mut overview.chats, other.chats);
    }
    overview.phone = phone(cx);
    Some(overview)
}

fn of_window(shell: &Shell, cx: &App) -> Option<Overview> {
    shell.agent.sessions.read(cx).loaded().then(|| {
        let (chats, devices) = shell.agent.sidebar.read(cx).system_menu(cx);
        Overview {
            chats,
            devices,
            phone: false,
        }
    })
}

/// The same conversation can be open in two windows. The one where more
/// happens knows how it stands.
fn merge(chats: &mut Vec<Chat>, others: Vec<Chat>) {
    for other in others {
        match chats.iter_mut().find(|c| c.same(&other)) {
            Some(chat) if chat.mark < other.mark => *chat = other,
            Some(_) => {}
            None => chats.push(other),
        }
    }
}

/// With no window, `last` is what the last one said.
pub(in crate::app) fn without_windows(last: &Overview, cx: &mut App) -> Overview {
    let devices = devices(last, cx);
    let mut chats: Vec<Chat> = last
        .chats
        .iter()
        // A closed window's own Agents stopped with it. What they left for the
        // user is still unread.
        .filter(|c| !c.machine.is_remote() && c.mark <= Mark::Failed)
        .filter(|c| devices.iter().any(|d| d.machine == c.machine))
        .cloned()
        .collect();
    if let (Some(feed), Some(directory)) = (computers::read_status_feed(cx), computers::current(cx))
    {
        chats.extend(remote_chats(last, &devices, feed.store(), |address| {
            directory
                .other_device(address)
                .map_or_else(|| address.to_owned(), |d| d.id.clone())
        }));
    }
    Overview {
        chats,
        devices,
        phone: phone(cx),
    }
}

fn devices(last: &Overview, cx: &mut App) -> Vec<Device> {
    let name = |machine: &Machine| {
        let known = last.devices.iter().find(|d| d.machine == *machine)?;
        Some(known.name.clone())
    };
    let mut devices = vec![Device {
        key: "local".into(),
        name: name(&Machine::Local).unwrap_or_else(|| computers::this_machine_label().into()),
        machine: Machine::Local,
        system: Some(po_client::server_access::local::platform().into()),
        note: None,
        reachable: true,
        chat: true,
        screen: false,
        files: true,
    }];
    let Some(preferences) = windows::preferences(cx) else {
        return devices;
    };
    if flags::cloud_enabled(&preferences, cx) {
        let catalog = cloud::global_catalog(cx);
        for entry in catalog.read(cx).visible_projects(cx) {
            let machine = Machine::cloud(&entry.id);
            devices.push(Device {
                name: name(&machine).unwrap_or(entry.name),
                key: entry.id,
                system: Some("linux".into()),
                note: None,
                reachable: true,
                chat: true,
                screen: right_sidebar::screen_offered(&machine, &preferences, cx),
                files: true,
                machine,
            });
        }
    }
    let Some(directory) = computers::current(cx) else {
        return devices;
    };
    for device in directory.others() {
        if directory.sidebar_hidden(&device.id) {
            continue;
        }
        let machine = Machine::remote(device.id.to_ascii_lowercase());
        let reachable = directory.reachable(device, cx);
        devices.push(Device {
            key: device.id.to_ascii_lowercase(),
            name: directory.device_label(device),
            system: Some(device.platform.clone()).filter(|p| !p.is_empty()),
            note: (!reachable).then(|| tr("hosts.catalog.offline")),
            reachable,
            chat: device.entry_project(None).is_some_and(|f| f.agent()),
            screen: right_sidebar::screen_offered(&machine, &preferences, cx),
            files: device.shared_paths().next().is_some(),
            machine,
        });
    }
    devices
}

/// The other computers keep working and reporting while no window is open.
/// `id_of`: the feed names a computer by its registration until it is known.
fn remote_chats(
    last: &Overview,
    devices: &[Device],
    store: &RemoteStatusStore,
    id_of: impl Fn(&str) -> String,
) -> Vec<Chat> {
    let mut chats = Vec::new();
    for (address, reported) in store.devices() {
        let machine = Machine::remote(id_of(address).to_ascii_lowercase());
        let Some(device) = devices
            .iter()
            .find(|d| d.machine == machine && d.reachable)
        else {
            continue;
        };
        for (session, entry) in &reported.sessions {
            let unread = store.is_unread(address, session);
            let Some(mark) = Mark::from_remote(Some(entry.state), unread) else {
                continue;
            };
            let known = last
                .chats
                .iter()
                .find(|c| c.machine == machine && c.thread.as_ref() == Some(session));
            let title = entry.title.as_deref();
            let title =
                title.and_then(crate::agent::contract::display_state::sanitize_session_title);
            chats.push(Chat {
                card: known.map_or_else(|| session.clone(), |c| c.card.clone()),
                thread: Some(session.clone()),
                title: title
                    .map(str::to_owned)
                    .or_else(|| known.map(|c| c.title.clone()))
                    .unwrap_or_else(|| tr("hosts.agent.remoteSessionFallback").into()),
                place: device.name.clone(),
                agent: known.and_then(|c| c.agent.clone()),
                mark,
                updated_at_ms: crate::clock::date_parse(&entry.occurred_at).unwrap_or_default(),
                machine: machine.clone(),
            });
        }
    }
    chats
}

fn phone(cx: &App) -> bool {
    windows::preferences(cx).is_some_and(|p| computers::saved_phone(&p, cx).is_some())
}

/// Another account's chats and computers are not this one's. What this
/// computer itself keeps stays.
pub(super) fn forget_account(overview: &mut Overview) {
    overview.chats.retain(|c| c.machine.is_local());
    overview.devices.retain(|d| d.machine.is_local());
}

pub(super) fn account(cx: &App) -> Option<String> {
    cloud_authority::account_key(cx)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/background/overview.rs"]
mod unit_tests;
