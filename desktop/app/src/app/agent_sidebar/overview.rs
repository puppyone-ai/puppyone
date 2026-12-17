//! Project the same authorized set, ordering, names and conversation marks as
//! the computer rail. No probes, activation, or history reads on navigation.
use super::*;
use crate::app::overview::{Activity, Computer};

impl AgentSidebar {
    pub(in crate::app) fn set_overview(&mut self, open: bool, cx: &mut Context<Self>) {
        self.overview = open;
        self.menu = None;
        self.customizing = None;
        self.mark_dirty(cx);
    }

    pub(in crate::app) fn add_computer(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if crate::features::flags::host_devices_enabled(&self.preferences, cx)
            && crate::features::cloud::account::has_account(cx)
        {
            self.open_menu(MenuTarget::AddComputer, at, cx);
        } else {
            self.menu = None;
            cx.emit(AgentSidebarEvent::NewCloudMachine);
        }
    }

    pub(super) fn overview_scope(
        &self,
        sessions: &Sessions,
        entries: &[CloudEntry],
        cx: &App,
    ) -> Vec<model::MachineDescriptor> {
        let mut scope = layout::SidebarLayout {
            rail_machines: self.resolve_machines(sessions, entries, cx),
            ..Default::default()
        };
        if self.view.groups_by_path()
            && self
                .preferences
                .read(cx)
                .state
                .experimental
                .left_sidebar_template
                .is_none()
            && let Some(spaces) = crate::features::cloud::global_machines_read(cx)
        {
            scope.group_computers(&sessions.active_machine(), spaces.machines());
        }
        scope.rail_machines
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
            return cards
                .filter(|c| {
                    !machine.is_local() || !self.local_only_filter || !s.is_card_remote_initiated(c)
                })
                .collect();
        };
        let Some(host) = crate::features::hosts::current(cx).and_then(|c| c.other_device(device))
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

    pub(in crate::app) fn computers(&self, cx: &App) -> Vec<Computer> {
        let s = self.sessions.read(cx);
        let machines = self.overview_scope(s, &self.visible_cloud_entries(s, cx), cx);
        machines
            .into_iter()
            .map(|m| {
                let mut activities = Vec::<Activity>::new();
                let mut recent = Vec::<(Option<i64>, Activity)>::new();
                let mut waiting = false;
                if !m.creating && m.remote_online != Some(false) {
                    for card in self.overview_cards(s, &m.machine, cx) {
                        let shown = self.card_presentation(s, card, cx);
                        recent.push((
                            shown.updated_at_ms,
                            Activity {
                                icon: shown.agent_icon_key,
                                mark: s.card_mark(card),
                                title: shown.title,
                                card: card.id.clone(),
                            },
                        ));
                        let mark = s.card_mark(card);
                        waiting |= mark == Some(Mark::Waiting);
                        let Some(icon) = s
                            .focused(card)
                            .or(card.sessions.first())
                            .and_then(|slot| s.icon_key(slot, cx))
                        else {
                            continue;
                        };
                        let match_at = activities
                            .iter()
                            .position(|a| a.icon.as_deref() == Some(icon.as_str()));
                        if match_at.is_some_and(|i| activities[i].mark >= mark) {
                            continue;
                        }
                        let a = Activity {
                            icon: Some(icon),
                            mark,
                            title: self.card_presentation(s, card, cx).title,
                            card: card.id.clone(),
                        };
                        if let Some(i) = match_at {
                            activities[i] = a;
                        } else {
                            activities.push(a);
                        }
                    }
                }
                activities.sort_by_key(|a| std::cmp::Reverse(a.mark));
                activities.truncate(3);
                recent.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
                let last_active = recent
                    .first()
                    .and_then(|(at, _)| *at)
                    .or_else(|| m.entry.as_ref().and_then(|e| e.updated));
                let kind = match &m.machine {
                    // The caption already names This Mac; the face says what it runs.
                    Machine::Local => platform_name(std::env::consts::OS)
                        .unwrap_or_else(|| tr("puppytwo.machine.thisComputer").into()),
                    Machine::Cloud(_) => tr("puppytwo.machine.cloudComputer").into(),
                    Machine::Remote(device) => crate::features::hosts::current(cx)
                        .and_then(|c| c.other_device(device))
                        .and_then(|d| platform_name(&d.platform))
                        .unwrap_or_default(),
                };
                Computer {
                    machine: m.machine,
                    key: m.key,
                    title: m.display_name,
                    identity: m.identity,
                    offline: m.remote_online == Some(false),
                    creating: m.creating,
                    waiting,
                    activities,
                    kind,
                    recent: recent.into_iter().take(3).map(|(_, a)| a).collect(),
                    last_active: model::format_compact_time(last_active),
                }
            })
            .collect()
    }

    pub(in crate::app) fn overview_glyph(icon: Option<&str>, t: &Theme) -> Div {
        card_mark::inline_agent_glyph(icon, visuals::sidebar().rail_icon, t)
    }
}

/// Operating systems are proper names in every language.
fn platform_name(platform: &str) -> Option<SharedString> {
    let p = platform.to_ascii_lowercase();
    Some(if p.contains("win") {
        "Windows".into()
    } else if p.contains("mac") || p.contains("darwin") {
        "macOS".into()
    } else if p.contains("linux") {
        "Linux".into()
    } else {
        return None;
    })
}
