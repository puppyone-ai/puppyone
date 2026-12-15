//! Projecting cards by execution path never changes their saved Space or session.
use super::layout::{CardRowStyle, LayoutBuilder, SidebarRowKind};
use super::model::MachineDescriptor;
use super::*;

#[derive(Clone, Debug)]
pub(super) enum PathHeading {
    Remote {
        device: String,
        folder: String,
        label: String,
        online: bool,
        agent: bool,
        authority: String,
    },
    Local {
        name: String,
        path: std::path::PathBuf,
        card: String,
    },
}

impl AgentSidebar {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn append_path_groups(
        &self,
        builder: &mut LayoutBuilder,
        s: &Sessions,
        machine: &MachineDescriptor,
        style: CardRowStyle,
        stride: f32,
        query: Option<&str>,
        display_index: &mut usize,
        cx: &App,
    ) -> bool {
        let matches = |card: &Card| query.is_none_or(|q| Self::card_matches(s, card, q));
        let mut push_card = |builder: &mut LayoutBuilder, card: &Card| {
            let index = *display_index;
            *display_index += 1;
            builder.push_row(
                format!("card:{}", card.id),
                stride,
                SidebarRowKind::Card {
                    card_id: card.id.clone(),
                    place: Place {
                        machine: card.machine.clone(),
                        space: card.space.clone(),
                    },
                    display_index: index,
                    style,
                    indent: SPACE_BODY_INSET,
                    subtitle: None,
                },
            );
        };
        if let Machine::Remote(device) = &machine.machine {
            let Some(host) =
                crate::features::hosts::current(cx).and_then(|c| c.other_device(device))
            else {
                return true;
            };
            let Some(authority) = crate::app::cloud_authority::account_key(cx) else {
                return true;
            };
            // Group once by identities, even when two directories have the same leaf name.
            let mut groups: std::collections::HashMap<&str, Vec<&Card>> = Default::default();
            for card in s
                .library()
                .cards
                .iter()
                .filter(|c| c.machine == machine.machine && s.listed(c) && matches(c))
            {
                let Some(session) = s.focused(card).or_else(|| card.sessions.first()) else {
                    continue;
                };
                if session.remote_device.as_ref() == Some(device)
                    && let Some(folder) = session.remote_folder.as_deref()
                {
                    groups.entry(folder).or_default().push(card);
                }
            }
            let mut paths: Vec<_> = host.shared_paths().collect();
            paths.sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
            for path in paths {
                let cards = groups.remove(path.id.as_str()).unwrap_or_default();
                if query.is_some() && (cards.is_empty() || !path.agent()) {
                    continue;
                }
                builder.push_row(
                    format!("path:{device}:{}", path.id),
                    SUBHEADING_HEIGHT,
                    SidebarRowKind::PathHeading(PathHeading::Remote {
                        device: device.clone(),
                        folder: path.id.clone(),
                        label: host.path_label(path),
                        online: machine.remote_online == Some(true),
                        agent: path.agent(),
                        authority: authority.clone(),
                    }),
                );
                if path.agent() {
                    for card in cards {
                        push_card(builder, card);
                    }
                }
            }
            return true;
        }
        // Preserve explicit Space layouts. Ungrouped home chats keep their own
        // heading when the local machine also has folder-specific conversations.
        if !machine.is_local() || s.library().spaces_of(&machine.machine).next().is_some() {
            return false;
        }
        let home = crate::platform::paths::home_dir();
        let mut folders = std::collections::BTreeMap::<_, Vec<&Card>>::new();
        let mut loose = Vec::new();
        for card in s.library().cards.iter().filter(|c| {
            c.machine.is_local()
                && s.listed(c)
                && matches(c)
                && (!self.local_only_filter || !s.is_card_remote_initiated(c))
        }) {
            let folder = s
                .focused(card)
                .or_else(|| card.sessions.first())
                .and_then(|c| c.folder.as_ref());
            if let Some(path) = folder.filter(|p| p.is_absolute() && *p != &home) {
                folders.entry(path).or_default().push(card);
            } else {
                loose.push(card);
            }
        }
        if folders.is_empty() {
            return false;
        }
        for (path, cards) in folders {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            builder.push_row(
                format!("local-path:{}", cards[0].id),
                SUBHEADING_HEIGHT,
                SidebarRowKind::PathHeading(PathHeading::Local {
                    name,
                    path: path.clone(),
                    card: cards[0].id.clone(),
                }),
            );
            for card in cards {
                push_card(builder, card);
            }
        }
        if !loose.is_empty() {
            builder.push_row(
                "local:home".into(),
                SUBHEADING_HEIGHT,
                SidebarRowKind::ChatsHeading {
                    machine: Machine::Local,
                    key: "rail-chats-local".into(),
                    indent: SECTION_ICON_ALIGN_INSET,
                },
            );
            for card in loose {
                push_card(builder, card);
            }
        }
        true
    }

    pub(super) fn path_heading(
        &self,
        heading: &PathHeading,
        sessions: &Sessions,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (key, name, tip, active, online, files_only) = match heading {
            PathHeading::Remote {
                device,
                folder,
                label,
                online,
                agent,
                ..
            } => {
                let hint = crate::features::hosts::current(cx)
                    .and_then(|c| c.path_hint(device, folder))
                    .unwrap_or_else(|| label.clone());
                (
                    format!("{device}-{folder}"),
                    label,
                    hint,
                    sessions.context().matches_remote(device, folder),
                    *online,
                    !agent,
                )
            }
            PathHeading::Local { name, path, card } => (
                format!("local-{card}"),
                name,
                path.display().to_string(),
                sessions.context().matches_local(path),
                true,
                false,
            ),
        };
        let selector = format!("agent-sidebar-path-{key}");
        let target = heading.clone();
        let generation = sessions.context().generation();
        let hover = t.hover;
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .h(px(SUBHEADING_HEIGHT))
            .px(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .gap(px(6.))
            .items_center()
            .rounded(px(6.))
            .text_size(px(theme::ty().left.meta))
            .text_color(if active { t.ink_secondary() } else { t.muted })
            .tooltip(tooltip(tip))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(files_only, |v| {
                v.child(
                    div()
                        .flex_shrink_0()
                        .text_color(t.muted)
                        .child(tr("hosts.paths.filesOnly")),
                )
            })
            .when(online, |v| {
                v.cursor(theme::clickable_cursor())
                    .hover(move |v| v.bg(hover))
                    .on_click(cx.listener(move |sidebar, _, window, cx| {
                        if !sidebar.sessions.read(cx).context().is_current(generation) {
                            return;
                        }
                        match &target {
                            PathHeading::Remote {
                                device,
                                folder,
                                authority,
                                ..
                            } => {
                                cx.emit(AgentSidebarEvent::OpenRemoteProject {
                                    device: device.clone(),
                                    folder: folder.clone(),
                                    authority: authority.clone(),
                                    generation,
                                });
                            }
                            PathHeading::Local { card, .. } => {
                                sidebar.sessions.update(cx, |s, cx| {
                                    s.show_card(card, None, window, cx);
                                })
                            }
                        }
                    }))
            })
            .into_any_element()
    }
}
