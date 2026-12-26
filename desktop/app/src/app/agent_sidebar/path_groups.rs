//! Projecting cards by execution path never changes their saved Space or session.
use super::layout::{CardRowStyle, LayoutBuilder, SidebarRowKind};
use super::model::MachineDescriptor;
use super::*;
use crate::theme::visuals;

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
        path: std::path::PathBuf,
        card: String,
    },
}

impl AgentSidebar {
    pub(super) fn has_remote_projects(
        &self,
        s: &Sessions,
        desc: &MachineDescriptor,
        cx: &App,
    ) -> bool {
        let Some(device) = desc.machine.remote_id() else {
            return false;
        };
        let Some(folder) = s
            .project_view(&desc.machine)
            .and_then(|v| v.folder.as_deref())
        else {
            return false;
        };
        crate::app::cloud_authority::account_key(cx).is_some()
            && crate::features::computers::current(cx)
                .and_then(|c| c.other_device(device))
                .is_some_and(|host| {
                    host.shared_paths()
                        .any(|p| p.id == folder && p.agent() && p.is_home)
                })
    }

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
        let flat = self.view.groups_by_path();
        let heading_height = builder.group_heading_height();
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
                    indent: if flat { 0. } else { SPACE_BODY_INSET },
                    subtitle: None,
                },
            );
        };
        if let Machine::Remote(device) = &machine.machine {
            let Some(host) =
                crate::features::computers::current(cx).and_then(|c| c.other_device(device))
            else {
                return true;
            };
            if flat && machine.remote_online == Some(false) {
                let status = crate::features::computers::presence(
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
                    SidebarRowKind::MachineStatus(status),
                );
                // Presence may briefly drop while the viewer reconnects.
                // Keep showing known chats for still-authorized paths below.
                if host.shared_paths().next().is_none() {
                    return true;
                }
            } else if flat && host.shared_paths().next().is_none() {
                builder.push_row(
                    format!("unshared:{device}"),
                    34.,
                    SidebarRowKind::MachineStatus(tr("hosts.paths.none").to_owned()),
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
            paths.sort_by_cached_key(|p| (!p.is_home, p.name.to_lowercase(), p.id.clone()));
            for path in paths {
                if path.is_home
                    && flat
                    && builder.mode.group_heading.is_some()
                    && self.has_remote_projects(s, machine, cx)
                {
                    continue;
                }
                let cards = groups.remove(path.id.as_str()).unwrap_or_default();
                if query.is_some() && (cards.is_empty() || !path.agent()) {
                    continue;
                }
                // Home chats belong directly under the computer title in
                // the default view. A custom layout retains its path rows.
                if flat && path.is_home {
                    if path.agent() {
                        for card in cards {
                            push_card(builder, card);
                        }
                    }
                    continue;
                }
                builder.push_row(
                    format!("path:{device}:{}", path.id),
                    heading_height,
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
        if !flat
            && (!machine.is_local() || s.library().session_groups_of(&machine.machine).next().is_some())
        {
            return false;
        }
        let home = crate::platform::paths::home_dir();
        let mut folders = std::collections::BTreeMap::<_, Vec<&Card>>::new();
        let mut loose = Vec::new();
        let place = Place::loose(machine.machine.clone());
        for card in s
            .library()
            .rows(&place)
            .filter(|c| s.listed(c) && matches(c))
        {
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
        if folders.is_empty() && !flat {
            return false;
        }
        if flat {
            if query.is_none() || !loose.is_empty() {
                builder.push_row(
                    format!("chats-heading:{}", machine.key),
                    SUBHEADING_HEIGHT,
                    SidebarRowKind::ChatsHeading {
                        machine: machine.machine.clone(),
                        key: format!("rail-chats-{}", machine.key),
                        indent: SECTION_ICON_ALIGN_INSET,
                    },
                );
            }
            for card in loose.drain(..) {
                push_card(builder, card);
            }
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
                heading_height,
                SidebarRowKind::PathHeading(PathHeading::Folder {
                    name,
                    parent,
                    path,
                    card: cards[0].id.clone(),
                }),
            );
            for card in cards {
                push_card(builder, card);
            }
        }
        if !flat && (query.is_none() || !loose.is_empty()) {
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
        let (key, name, parent, online, files_only) = match heading {
            PathHeading::Remote {
                device,
                folder,
                label,
                online,
                agent,
                ..
            } => (format!("{device}-{folder}"), label, None, *online, !agent),
            PathHeading::Folder {
                name, parent, card, ..
            } => (
                format!("local-{card}"),
                name,
                parent.as_deref(),
                true,
                false,
            ),
        };
        let metrics = self.layout.mode.group_heading;
        let flat = metrics.is_some();
        let hover = t.hover;
        let selector = format!("agent-sidebar-path-{key}");
        let target = heading.clone();
        let generation = sessions.context().generation();
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .h(px(metrics.map_or(SUBHEADING_HEIGHT, |h| h.height)))
            .px(px(
                metrics.map_or(metric::SIDEBAR_ROW_CONTENT_LEFT, |h| h.padding)
            ))
            .gap(px(visuals::spacing().inline))
            .items_center()
            .rounded(px(visuals::corners().button))
            .text_size(px(theme::ty().left.meta))
            .when(!flat, |d| {
                let (active, tip) = match heading {
                    PathHeading::Remote { device, folder, .. } => (
                        sessions.context().matches_remote(device, folder),
                        crate::features::computers::current(cx)
                            .and_then(|c| c.path_hint(device, folder))
                            .unwrap_or_else(|| name.clone()),
                    ),
                    PathHeading::Folder { path, .. } => (
                        sessions.context().matches_local(path),
                        path.display().to_string(),
                    ),
                };
                d.text_color(if active { t.ink_secondary() } else { t.muted })
                    .tooltip(tooltip(tip))
            })
            .child(self.group_label(name.clone(), t))
            .when_some(parent.filter(|_| flat), |d, label| {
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
                        .text_color(if flat {
                            theme::location_ink(t)
                        } else {
                            t.muted
                        })
                        .child(tr("hosts.paths.filesOnly")),
                )
            })
            .when(online, |v| {
                v.cursor(theme::clickable_cursor())
                    .when(!flat, |d| d.hover(move |v| v.bg(hover)))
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
                            PathHeading::Folder { card, .. } => {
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
