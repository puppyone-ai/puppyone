//! Pure presentation view-model for [`AgentSidebar`]: resolves visible
//! computers (`This Mac` + Cloud Computers) and per-card display metadata once
//! so every experimental layout strategy (`Default`, `ComputerRail`,
//! `MachineSections`, `TwoLine`) renders the exact same authoritative data
//! with zero duplication.
use super::layout::Summary;
use super::*;

/// Resolved presentation descriptor for one computer in the sidebar.
#[derive(Clone)]
pub(super) struct MachineDescriptor {
    pub machine: Machine,
    /// `"local"` for This Mac, or the Cloud project id (or `"__creating__"`
    /// before the server `create_project` RPC returns an id).
    pub key: String,
    pub display_name: SharedString,
    pub identity: ComputerIdentity,
    /// Whether this Cloud Computer is currently opening/connecting (for the
    /// quiet heading spinner only).
    pub connecting: bool,
    /// Whether this Cloud Computer is still being created & provisioned
    /// (renders as loading/"Creating…" and blocks entering until `Live`).
    pub creating: bool,
    pub summary: Summary,
    pub entry: Option<CloudEntry>,
    /// Present for `Machine::Remote`: whether the physical computer is online.
    pub remote_online: Option<bool>,
    /// Present for `Machine::Remote`: whether OS notifications are muted for this computer.
    pub remote_muted: bool,
    /// Present for `Machine::Remote`: whether this computer currently exposes an online `folder.agent` folder.
    pub remote_can_chat: bool,
}

impl MachineDescriptor {
    pub(super) fn is_local(&self) -> bool {
        matches!(self.machine, Machine::Local)
    }

    pub(super) fn is_remote(&self) -> bool {
        matches!(self.machine, Machine::Remote(_))
    }
}

/// Resolved presentation data for one sidebar card row across all layouts.
pub(super) struct CardPresentation {
    pub title: SharedString,
    pub draft: bool,
    pub shown: bool,
    pub mark: Option<Mark>,
    pub unread: bool,
    pub agent_icon_key: Option<String>,
    /// Distinct provider/agent icon keys for this card (focused session first)
    /// so two-line rows render icon-only provider marks at the far right of line 2.
    pub agent_icon_keys: Vec<Option<String>>,
    pub is_teammate: bool,
    pub owner_name: Option<String>,
    pub owner_tone_key: Option<String>,
    pub is_locked_own: bool,
    pub is_shared_team: bool,
    pub chat_origin: Option<(crate::workspace::cloud::chat_apps::Platform, String)>,
    pub updated_at_ms: Option<i64>,
    /// Optional compact cross-machine status/origin label (`"来自其他电脑"`, `"未知"`, `"等你批准"`, `"等你回答"`).
    pub remote_badge: Option<SharedString>,
}

/// Formats an optional Unix-millisecond timestamp as a compact localized
/// relative time for recent activity (< 7 days: "Now", "5m ago", "4h ago",
/// "Yesterday", "3d ago", "4小时前", "昨天") and a compact date for older
/// sessions ("Nov 29", "11月29日", etc.). Returns `None` when no real timestamp
/// has been recorded.
pub(super) fn format_compact_time(updated_at_ms: Option<i64>) -> Option<String> {
    let ms = updated_at_ms.filter(|&v| v > 0)?;
    let now_ms = crate::clock::now_ms();
    let delta_secs = ((now_ms - ms) / 1_000).max(0);
    let round = |unit: i64| (delta_secs + unit / 2) / unit;
    let cap_ascii = |raw: String| -> String {
        let mut chars = raw.chars();
        match chars.next() {
            Some(c) if c.is_ascii_lowercase() => {
                let mut out = String::with_capacity(raw.len());
                out.push(c.to_ascii_uppercase());
                out.push_str(chars.as_str());
                out
            }
            _ => raw,
        }
    };
    let formatted = match delta_secs {
        d if d < 60 => cap_ascii(crate::localization::relative_now().to_owned()),
        d if d < 3_600 => crate::localization::relative_past_short(
            round(60).max(1),
            crate::localization::TimeUnit::Minute,
        ),
        d if d < 86_400 => crate::localization::relative_past_short(
            round(3_600).max(1),
            crate::localization::TimeUnit::Hour,
        ),
        d if d < 604_800 => match round(86_400).max(1) {
            1 => cap_ascii(crate::localization::relative_day(-1)),
            n => crate::localization::relative_past_short(n, crate::localization::TimeUnit::Day),
        },
        _ => crate::platform::locale_format::compact_date(ms),
    };
    (!formatted.is_empty()).then_some(formatted)
}

impl AgentSidebar {
    /// Whether Cloud Computer `project_id` is currently opening/connecting.
    pub(super) fn is_cloud_connecting(&self, s: &Sessions, project_id: &str, cx: &App) -> bool {
        !s.is_cloud_live(project_id, cx)
            && (self.opening_cloud.as_deref() == Some(project_id)
                || matches!(
                    s.cloud_state(project_id, cx),
                    CloudConnectionState::Connecting { .. }
                ))
    }

    /// Resolves `This Mac` plus every visible Cloud Computer into a unified
    /// list of [`MachineDescriptor`]s shared by all sidebar layouts.
    pub(super) fn resolve_machines(
        &self,
        s: &Sessions,
        cloud_entries: &[CloudEntry],
        cx: &App,
    ) -> Vec<MachineDescriptor> {
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|e| e.id.as_str()).collect();
        let identities = s.library().resolve_computer_identities(&cloud_ids);
        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let local_name: SharedString = local_identity
            .name
            .clone()
            .unwrap_or_else(|| crate::app::agent_bench::this_machine_label().to_owned())
            .into();

        let mut out = Vec::with_capacity(1 + cloud_entries.len() + 1);
        out.push(MachineDescriptor {
            machine: Machine::Local,
            key: "local".into(),
            display_name: local_name,
            identity: local_identity,
            connecting: false,
            creating: false,
            summary: Self::machine_summary(s, &Machine::Local),
            entry: None,
            remote_online: None,
            remote_muted: false,
            remote_can_chat: false,
        });

        let creating_machine = self.catalog.read(cx).creating.clone();
        let mut creating_matched = false;
        let fallback = ComputerIdentity::local_default();
        for entry in cloud_entries {
            let is_creating = creating_machine
                .as_ref()
                .and_then(|cm| cm.project_id.as_deref())
                == Some(entry.id.as_str());
            if is_creating {
                creating_matched = true;
            }
            let identity = identities.get(&entry.id).unwrap_or(&fallback).clone();
            let display_name: SharedString = identity
                .name
                .clone()
                .unwrap_or_else(|| entry.name.clone())
                .into();
            let machine = Machine::Cloud(entry.id.clone());
            let connecting = is_creating || self.is_cloud_connecting(s, &entry.id, cx);
            out.push(MachineDescriptor {
                summary: Self::machine_summary(s, &machine),
                machine,
                key: entry.id.clone(),
                display_name,
                identity,
                connecting,
                creating: is_creating,
                entry: Some(entry.clone()),
                remote_online: None,
                remote_muted: false,
                remote_can_chat: false,
            });
        }
        if let Some(cm) = creating_machine
            && !creating_matched
        {
            let key = cm
                .project_id
                .clone()
                .unwrap_or_else(|| "__creating__".to_owned());
            let identity = ComputerIdentity {
                name: Some(cm.name.clone()),
                shape: cm.shape,
                color: cm.color,
                banner_color: None,
                banner: None,
            };
            // Place the creating placeholder right at the top of the Cloud
            // machines (index 1, after `This Mac`) so it does not jump when
            // `create_project` completes and the catalog sorts the newest
            // machine first.
            out.insert(
                1,
                MachineDescriptor {
                    machine: Machine::Cloud(key.clone()),
                    key,
                    display_name: cm.name.into(),
                    identity,
                    connecting: true,
                    creating: true,
                    summary: Summary::default(),
                    entry: None,
                    remote_online: None,
                    remote_muted: false,
                    remote_can_chat: false,
                },
            );
        }
        if crate::features::flags::host_devices_enabled(&self.preferences, cx) {
            let mut seen_remote: HashSet<String> = HashSet::new();
            let feed = crate::features::hosts::read_status_feed(cx);
            if let Some(catalog) = crate::features::hosts::read(cx) {
                for dev in catalog.others() {
                    let dev_id = dev.id.to_lowercase();
                    seen_remote.insert(dev_id.clone());
                    let feed_dev = feed.and_then(|f| f.device(&dev_id));
                    let online = feed_dev.map(|d| d.online).unwrap_or(dev.online);
                    let muted = feed.is_some_and(|f| f.is_device_muted(&dev_id));
                    let can_chat = online
                        && !dev.paused()
                        && dev
                            .folders
                            .iter()
                            .any(|f| f.state == "active" && !f.paused() && f.agent());
                    let machine = Machine::Remote(dev_id.clone());
                    let name = if dev.name.trim().is_empty() {
                        tr("hosts.settings.others").to_owned()
                    } else {
                        dev.name.clone()
                    };
                    let mut identity = ComputerIdentity::local_default();
                    identity.name = Some(name.clone());
                    out.push(MachineDescriptor {
                        summary: Self::machine_summary(s, &machine),
                        machine,
                        key: dev_id,
                        display_name: name.into(),
                        identity,
                        connecting: false,
                        creating: false,
                        entry: None,
                        remote_online: Some(online),
                        remote_muted: muted,
                        remote_can_chat: can_chat,
                    });
                }
            }
            if let Some(feed) = feed {
                let mut extra: Vec<_> = feed
                    .devices()
                    .values()
                    .filter(|d| !seen_remote.contains(&d.device_id.to_lowercase()))
                    .collect();
                extra.sort_by_key(|d| d.name.to_lowercase());
                for dev in extra {
                    let dev_id = dev.device_id.to_lowercase();
                    let muted = feed.is_device_muted(&dev_id);
                    let machine = Machine::Remote(dev_id.clone());
                    let name = if dev.name.trim().is_empty() {
                        tr("hosts.settings.others").to_owned()
                    } else {
                        dev.name.clone()
                    };
                    let mut identity = ComputerIdentity::local_default();
                    identity.name = Some(name.clone());
                    out.push(MachineDescriptor {
                        summary: Self::machine_summary(s, &machine),
                        machine,
                        key: dev_id,
                        display_name: name.into(),
                        identity,
                        connecting: false,
                        creating: false,
                        entry: None,
                        remote_online: Some(dev.online),
                        remote_muted: muted,
                        remote_can_chat: false,
                    });
                }
            }
        }
        out
    }

    /// Projects one [`Card`] into its display-ready [`CardPresentation`].
    pub(super) fn card_presentation(
        &self,
        s: &Sessions,
        card: &Card,
        cx: &App,
    ) -> CardPresentation {
        // A card is only an unsent draft while none of its sessions has started
        // (`!s.listed(card)`). Cloud/remote chats can already be live and listed
        // before their server `thread` id lands in `session.saved`; checking
        // `card.is_draft()` alone wrongly painted those active titles in `t.subtle`.
        let draft = !s.listed(card);
        let fallback_title = if card.machine.is_remote() {
            tr("hosts.agent.remoteSessionFallback")
        } else {
            tr("puppytwo.sidebar.newChat")
        };
        let title: SharedString = card
            .title()
            .and_then(crate::agent::contract::display_state::sanitize_session_title)
            .map_or_else(|| fallback_title.to_owned(), str::to_owned)
            .into();
        let shown = s.shown() == Some(card.id.as_str());
        let mark = s.card_mark(card);
        let unread = !draft && mark == Some(Mark::Unread);
        let front = s.focused(card).or(card.sessions.first());
        let agent_icon_key = front.and_then(|c| s.icon_key(c, cx));
        let mut agent_icon_keys = Vec::with_capacity(card.sessions.len().max(1));
        agent_icon_keys.push(agent_icon_key.clone());
        for session in &card.sessions {
            let key = s.icon_key(session, cx);
            if !agent_icon_keys.contains(&key) {
                agent_icon_keys.push(key);
            }
        }

        let cloud_pid = front.and_then(|c| c.cloud_project.as_deref());
        let is_team_cloud = cloud_pid.is_some_and(|pid| s.is_team_cloud(pid, cx));
        let current_user = cloud_pid.and_then(|pid| s.current_cloud_user(pid, cx));
        let is_teammate = front.is_some_and(|c| {
            c.owner_user_id.as_deref().is_some_and(|uid| {
                !uid.is_empty()
                    && current_user
                        .as_deref()
                        .is_some_and(|me| !me.is_empty() && uid != me)
            })
        });
        let is_locked_own =
            is_team_cloud && !is_teammate && !draft && front.is_some_and(|c| !c.shared);
        let is_shared_team = is_team_cloud && !draft && front.is_some_and(|c| c.shared);
        // Only built-in Cloud Agent sessions (never Local, never a cloud
        // computer's own Claude Code / Codex) can carry a chat app origin badge.
        let chat_origin = if !draft
            && let Some(session) = front
            && !matches!(
                session.saved.as_ref(),
                Some(crate::features::agent_bench::RetainedItem::Chat {
                    runtime,
                    runtime_id,
                    thread,
                    ..
                }) if crate::features::cloud::retained_computer_chat(
                    runtime_id.as_deref(),
                    runtime.as_str(),
                    thread.as_deref(),
                )
                .is_some_and(|(agent, _)| {
                    !crate::features::cloud::agent_compute::is_built_in_agent(&agent)
                })
            )
            && let (Some(pid), Some(sid)) = (session.cloud_project.as_deref(), session.thread_id())
        {
            crate::features::cloud::read_global_chat_sessions(cx)
                .and_then(|idx| idx.session_link(pid, sid))
                .map(|link| (link.platform, link.chat_name.clone()))
        } else {
            None
        };

        let (owner_name, owner_tone_key) = if is_teammate && let Some(session) = front {
            let name = session
                .owner_name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    session
                        .owner_user_id
                        .as_deref()
                        .filter(|uid| !uid.is_empty())
                        .map(|uid| uid.chars().take(8).collect())
                })
                .unwrap_or_else(|| tr("cloud.agent.sender.teammate").to_owned());
            let tone = session.owner_user_id.as_deref().unwrap_or(&name).to_owned();
            (Some(name), Some(tone))
        } else {
            (None, None)
        };

        let remote_badge = if s.is_card_remote_initiated(card) {
            Some(SharedString::from(tr("hosts.agent.fromOtherComputer")))
        } else {
            use crate::workspace::hosts::status_client::RemoteSessionState;
            match s.remote_session_state(card) {
                Some(RemoteSessionState::Unknown) => {
                    Some(SharedString::from(tr("hosts.agent.state.unknown")))
                }
                Some(RemoteSessionState::AppNotRunning) => {
                    Some(SharedString::from(tr("hosts.agent.state.appNotRunning")))
                }
                Some(RemoteSessionState::NeedsApproval) => {
                    Some(SharedString::from(tr("hosts.agent.state.needsApproval")))
                }
                Some(RemoteSessionState::NeedsAnswer) => {
                    Some(SharedString::from(tr("hosts.agent.state.needsAnswer")))
                }
                _ => None,
            }
        };

        CardPresentation {
            title,
            draft,
            shown,
            mark,
            unread,
            agent_icon_key,
            agent_icon_keys,
            is_teammate,
            owner_name,
            owner_tone_key,
            is_locked_own,
            is_shared_team,
            chat_origin,
            updated_at_ms: card.updated_at_ms(),
            remote_badge,
        }
    }
}
