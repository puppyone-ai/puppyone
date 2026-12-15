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
    Folder {
        name: String,
        parent: Option<String>,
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
        let mut push_card = |builder: &mut LayoutBuilder, card: &Card, grouped: bool| {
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
                    indent: if grouped { 12. } else { 0. },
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
            if machine.remote_online == Some(false) {
                let status = crate::features::hosts::presence(
                    false,
                    host.last_seen_at.as_deref(),
                    chrono::Utc::now().timestamp(),
                );
                let offline = tr("hosts.catalog.offline");
                let status = if status == offline {
                    status
                } else {
                    format!("{offline} · {status}")
                };
                builder.push_row(
                    format!("offline:{device}"),
                    34.,
                    SidebarRowKind::Offline(status),
                );
                return true;
            }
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
                    SUBHEADING_HEIGHT + 8.,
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
                        push_card(builder, card, true);
                    }
                }
            }
            return true;
        }
        let home = crate::platform::paths::home_dir();
        let mut folders = std::collections::BTreeMap::<_, Vec<&Card>>::new();
        let mut loose = Vec::new();
        let place = Place::loose(machine.machine.clone());
        for card in s.library().rows(&place).filter(|c| {
            s.listed(c)
                && matches(c)
                && (!c.machine.is_local()
                    || !self.local_only_filter
                    || !s.is_card_remote_initiated(c))
        }) {
            let folder = s
                .focused(card)
                .or_else(|| card.sessions.first())
                .and_then(|c| c.folder.as_deref());
            if let Some(path) = folder.filter(|path| {
                if machine.is_local() {
                    path.is_absolute() && *path != home
                } else {
                    // A cloud path has POSIX syntax even on Windows.
                    path.to_string_lossy().starts_with("/workspace/")
                        && path.to_string_lossy().trim_end_matches('/') != "/workspace"
                }
            }) {
                folders.entry(path.to_path_buf()).or_default().push(card);
            } else {
                loose.push(card);
            }
        }
        if folders.is_empty() && loose.is_empty() {
            return false;
        }
        for card in loose {
            push_card(builder, card, false);
        }
        let mut leaves = std::collections::HashMap::new();
        for path in folders.keys() {
            *leaves
                .entry(path.file_name().unwrap_or(path.as_os_str()).to_owned())
                .or_insert(0usize) += 1;
        }
        for (path, cards) in folders {
            let duplicate = leaves[path.file_name().unwrap_or(path.as_os_str())] > 1;
            let parent = path
                .parent()
                .and_then(|p| p.file_name())
                .filter(|_| duplicate)
                .map(|name| name.to_string_lossy().into_owned());
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            builder.push_row(
                format!("local-path:{}", cards[0].id),
                SUBHEADING_HEIGHT + 8.,
                SidebarRowKind::PathHeading(PathHeading::Folder {
                    name,
                    parent,
                    card: cards[0].id.clone(),
                }),
            );
            for card in cards {
                push_card(builder, card, true);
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
        let (key, name, parent, online, files_only) = match heading {
            PathHeading::Remote {
                device,
                folder,
                label,
                online,
                agent,
                ..
            } => (format!("{device}-{folder}"), label, None, *online, !agent),
            PathHeading::Folder { name, parent, card } => (
                format!("local-{card}"),
                name,
                parent.as_deref(),
                true,
                false,
            ),
        };
        let selector = format!("agent-sidebar-path-{key}");
        let target = heading.clone();
        let generation = sessions.context().generation();
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .mt(px(8.))
            .h(px(SUBHEADING_HEIGHT))
            .px(px(8.))
            .gap(px(6.))
            .items_center()
            .rounded(px(6.))
            .text_size(px((theme::ty().left.content - 1.).max(11.)))
            .text_color(theme::location_ink(t))
            .child(div().min_w_0().truncate().child(name.clone()))
            .when_some(parent, |d, label| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(t.ink_tertiary())
                        .child(label.to_owned()),
                )
            })
            .child(div().flex_1())
            .when(files_only, |v| {
                v.child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme::location_ink(t))
                        .child(tr("hosts.paths.filesOnly")),
                )
            })
            .when(online, |v| {
                v.cursor(theme::clickable_cursor()).on_click(cx.listener(
                    move |sidebar, _, window, cx| {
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
                            PathHeading::Folder { card, .. } => {
                                sidebar.sessions.update(cx, |s, cx| {
                                    s.show_card(card, None, window, cx);
                                })
                            }
                        }
                    },
                ))
            })
            .into_any_element()
    }
}
