//! Project the same authorized set, ordering, names and conversation marks as
//! the computer rail. No probes, activation, or history reads on navigation.
use super::*;
use crate::app::{
    background::{Chat, Device, Thread},
    overview::{Activity, Computer},
    right_sidebar::screen_offered,
};
use crate::features::agent_bench::SHELL_MARK;

/// `darwin`, `win32` or `linux`, as the computer reported it.
fn machine_system(machine: &Machine, cx: &App) -> Option<String> {
    match machine {
        Machine::Local => Some(po_client::server_access::local::platform().to_owned()),
        // Every Cloud Computer runs the same image.
        Machine::Cloud(_) => Some("linux".to_owned()),
        Machine::Remote(id) => crate::features::computers::current(cx)?
            .other_device(id)
            .map(|d| d.platform.clone())
            .filter(|platform| !platform.is_empty()),
    }
}

impl AgentSidebar {
    pub(in crate::app) fn set_overview(
        &mut self,
        open: bool,
        chat_open: bool,
        cx: &mut Context<Self>,
    ) {
        self.overview = open;
        self.overview_chat_open = open && chat_open;
        self.menu = None;
        self.customizing = None;
        self.mark_dirty(cx);
    }

    pub(super) fn overview_scope(
        &self,
        sessions: &Sessions,
        entries: &[CloudEntry],
        cx: &App,
    ) -> Vec<model::MachineDescriptor> {
        self.resolve_machines(sessions, entries, cx)
    }

    // The compact list omits path headings, never the access checks those
    // headings normally provide. Re-check again on activation.
    pub(in crate::app) fn overview_cards<'a>(
        &self,
        s: &'a Sessions,
        machine: &Machine,
        cx: &App,
    ) -> Vec<&'a Card> {
        let cards = s
            .library()
            .cards
            .iter()
            .filter(|c| c.machine == *machine && s.listed(c));
        let Machine::Remote(device) = machine else {
            return cards.collect();
        };
        let Some(host) = crate::features::computers::current(cx).and_then(|c| c.other_device(device))
        else {
            return Vec::new();
        };
        if crate::app::cloud_authority::account_key(cx).is_none() {
            return Vec::new();
        }
        cards
            .filter(|card| {
                s.focused(card)
                    .or(card.sessions.first())
                    .is_some_and(|slot| {
                        slot.remote_device.as_ref() == Some(device)
                            && host.shared_paths().any(|path| {
                                path.agent() && slot.remote_folder.as_ref() == Some(&path.id)
                            })
                    })
            })
            .collect()
    }

    /// Validate a bookmark without rebuilding the activity rows of every computer.
    pub(in crate::app) fn overview_available(&self, machine: &Machine, cx: &App) -> bool {
        let s = self.sessions.read(cx);
        self.overview_scope(s, &self.visible_cloud_entries(s, cx), cx)
            .iter()
            .any(|m| &m.machine == machine && !m.creating && m.remote_online != Some(false))
    }

    /// Whether `machine` left for good. While its list is being read again, a
    /// computer the list does not name yet is not gone.
    pub(in crate::app) fn computer_gone(&self, machine: &Machine, cx: &App) -> bool {
        use crate::features::flags;
        let complete = match machine {
            Machine::Local => return false,
            _ if crate::app::cloud_authority::account_key(cx).is_none() => true,
            Machine::Cloud(_) => {
                !flags::cloud_enabled(&self.preferences, cx)
                    || self.catalog.read(cx).listing_is_complete(cx)
            }
            Machine::Remote(_) => {
                !flags::personal_computers_available(cx)
                    || crate::features::computers::current(cx).is_some()
            }
        };
        let s = self.sessions.read(cx);
        complete
            && !self
                .overview_scope(s, &self.visible_cloud_entries(s, cx), cx)
                .iter()
                .any(|m| m.machine == *machine)
    }

    pub(in crate::app) fn computers(&self, cx: &App) -> Vec<Computer> {
        let s = self.sessions.read(cx);
        let machines = self.overview_scope(s, &self.visible_cloud_entries(s, cx), cx);
        let devices = self.sidebar_computers(cx);
        machines
            .into_iter()
            .map(|m| {
                let mut activities = Vec::<Activity>::new();
                let mut latest: Option<i64> = None;
                let mut waiting = false;
                if !m.creating && m.remote_online != Some(false) {
                    for card in self.overview_cards(s, &m.machine, cx) {
                        let presentation = self.card_presentation(s, card, cx);
                        latest = latest.max(presentation.updated_at_ms);
                        let mark = s.card_mark(card);
                        waiting |= mark == Some(Mark::Waiting);
                        let icon = s
                            .focused(card)
                            .or(card.sessions.first())
                            .and_then(|slot| s.icon_key(slot, cx));
                        // Only the split overview groups conversations by Agent.
                        let match_at = if devices {
                            None
                        } else {
                            let Some(key) = icon.as_deref() else { continue };
                            activities
                                .iter()
                                .position(|a| a.icon.as_deref() == Some(key))
                        };
                        if match_at.is_some_and(|i| activities[i].mark >= mark) {
                            continue;
                        }
                        let a = Activity {
                            icon,
                            mark,
                            updated_at_ms: presentation.updated_at_ms,
                            title: presentation.title,
                            card: card.id.clone(),
                        };
                        if let Some(i) = match_at {
                            activities[i] = a;
                        } else {
                            activities.push(a);
                        }
                    }
                }
                if devices {
                    activities.sort_by_key(|a| {
                        let priority = match a.mark {
                            Some(Mark::Waiting) => 0,
                            Some(Mark::Unread | Mark::Failed) => 1,
                            Some(Mark::Running) => 2,
                            None => 3,
                        };
                        (priority, std::cmp::Reverse(a.updated_at_ms))
                    });
                } else {
                    activities.sort_by_key(|a| std::cmp::Reverse(a.mark));
                }
                activities.truncate(3);
                let device = m.machine.remote_id().and_then(|id| {
                    crate::features::computers::current(cx)?.other_device(id)
                });
                let system = machine_system(&m.machine, cx);
                let last_active = latest
                    .or_else(|| m.entry.as_ref().and_then(|e| e.updated))
                    .or_else(|| {
                        let seen = device.filter(|_| m.remote_online == Some(false))?;
                        let seen = seen.last_seen_at.as_deref()?;
                        let at = chrono::DateTime::parse_from_rfc3339(seen).ok()?;
                        Some(at.timestamp_millis())
                    });
                let presence = m.presence(s, cx);
                let away = presence.away();
                Computer {
                    presence,
                    machine: m.machine,
                    key: m.key,
                    title: m.display_name,
                    identity: m.identity,
                    system,
                    offline: m.remote_online == Some(false),
                    away,
                    creating: m.creating,
                    connecting: m.connecting,
                    // The same signal as the computer's dot in the sidebar.
                    waiting: waiting || m.summary.waiting > 0,
                    activities,
                    last_active,
                }
            })
            .collect()
    }

    /// The system menu lists the same computers, and of their chats the ones
    /// with a mark, whatever this sidebar groups, folds or searches for.
    pub(in crate::app) fn system_menu(&self, cx: &App) -> (Vec<Chat>, Vec<Device>) {
        let s = self.sessions.read(cx);
        let mut chats = Vec::new();
        let mut devices = Vec::new();
        for m in self.overview_scope(s, &self.visible_cloud_entries(s, cx), cx) {
            let reachable = !m.creating && m.remote_online != Some(false);
            if reachable {
                for card in self.overview_cards(s, &m.machine, cx) {
                    let Some(mark) = s.card_mark(card) else {
                        continue;
                    };
                    let front = s.focused(card).or(card.sessions.first());
                    let agent = front.and_then(|slot| s.icon_key(slot, cx));
                    // A server left running in a terminal is nobody's work.
                    if mark == Mark::Running && agent.as_deref() == Some(SHELL_MARK) {
                        continue;
                    }
                    let shown = self.card_presentation(s, card, cx);
                    let title = match shown.title.trim() {
                        "" => tr("hosts.agent.remoteSessionFallback"),
                        title => title,
                    };
                    chats.push(Chat {
                        card: card.id.clone(),
                        thread: front.and_then(|slot| slot.thread_id()).map(str::to_owned),
                        title: title.to_owned(),
                        place: m.display_name.to_string(),
                        agent,
                        mark,
                        updated_at_ms: shown.updated_at_ms.unwrap_or_default(),
                        machine: m.machine.clone(),
                    });
                }
            }
            let files = m.machine.remote_id().is_none_or(|id| {
                crate::features::computers::current(cx)
                    .and_then(|c| c.other_device(id))
                    .is_some_and(|device| device.shared_paths().next().is_some())
            });
            let presence = m.presence(s, cx);
            devices.push(Device {
                name: m.display_name.to_string(),
                system: machine_system(&m.machine, cx),
                note: (!reachable)
                    .then(|| presence.key())
                    .or_else(|| presence.away())
                    .map(tr),
                reachable,
                chat: !m.is_remote() || m.remote_can_chat,
                screen: screen_offered(&m.machine, &self.preferences, cx),
                files,
                key: m.key,
                machine: m.machine,
            });
        }
        (chats, devices)
    }

    /// The card of a conversation another window, or the status feed, named.
    pub(in crate::app) fn card_of_thread(&self, (machine, thread): &Thread, cx: &App) -> Option<String> {
        let s = self.sessions.read(cx);
        self.overview_cards(s, machine, cx)
            .into_iter()
            .find(|card| {
                card.sessions
                    .iter()
                    .any(|slot| slot.thread_id() == Some(thread))
            })
            .map(|card| card.id.clone())
    }

    /// "2h ago" for a Unix-millisecond time, as the sidebar writes it.
    pub(in crate::app) fn compact_time(at_ms: i64) -> Option<String> {
        model::format_compact_time(Some(at_ms))
    }

    pub(in crate::app) fn overview_glyph(icon: Option<&str>, t: &Theme) -> Div {
        card_mark::inline_agent_glyph(icon, visuals::sidebar().rail_icon, t)
    }
}
