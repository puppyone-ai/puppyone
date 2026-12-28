//! Three native list strategies shared by all sidebar templates.
use super::layout::ListMode;
use super::layout::{
    CardRowStyle, LayoutBuilder, MACHINE_GAP, MachineBlockSpan, MachineMeta,
    SECTION_GAP, SECTION_PREVIEW_LIMIT, SECTION_TOP_PAD, SHOW_MORE_HEIGHT, SidebarLayout,
    SidebarRowKind, Summary, TOP_PAD,
};
use super::model::MachineDescriptor;
use super::*;
use po_ui_templates::sidebar::Source;

impl AgentSidebar {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_layout_for_mode(
        &self,
        mode: ListMode,
        s: &Sessions,
        machines: &[MachineDescriptor],
        active_hosted: Option<&str>,
        query: Option<&str>,
        row_stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        let row_style = if mode.two_line {
            CardRowStyle::TwoLine
        } else {
            CardRowStyle::Standard
        };
        match mode.source {
            Source::MachineTree => self.build_default_tree_layout(
                s,
                machines,
                active_hosted,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            Source::SelectedMachine => self.build_selected_machine_layout(
                mode,
                row_style,
                s,
                machines,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            Source::MachineSections => self.build_machine_sections_layout(
                mode,
                row_style,
                s,
                machines,
                active_hosted,
                query,
                row_stride,
                heading_height,
                cx,
            ),
        }
    }

    /// Whether the Cloud Computer catalog loading/failure banner should appear
    /// when no Cloud entries are currently listed.
    fn cloud_status_banner_state(
        &self,
        machines: &[MachineDescriptor],
        active_hosted: Option<&str>,
        query: Option<&str>,
        cx: &App,
    ) -> Option<bool> {
        let has_cloud = machines
            .iter()
            .any(|m| matches!(m.machine, Machine::Cloud(_)));
        if has_cloud || query.is_some() {
            return None;
        }
        #[cfg(feature = "dev-capture")]
        let lab = self.lab_cloud.is_some();
        #[cfg(not(feature = "dev-capture"))]
        let lab = false;
        let cloud_visible = lab
            || active_hosted.is_some()
            || (crate::features::flags::cloud_enabled(&self.preferences, cx)
                && matches!(user_account::state(cx), UserAccountState::SignedIn { .. }));
        if !cloud_visible {
            return None;
        }
        match &self.catalog.read(cx).state {
            CatalogState::Loading => Some(false),
            CatalogState::Failed => Some(true),
            CatalogState::Idle | CatalogState::Ready(_) => None,
        }
    }

    fn machine_meta_for(
        desc: &MachineDescriptor,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
    ) -> MachineMeta {
        if desc.creating {
            return MachineMeta::Creating {
                key: desc.key.clone(),
                display_name: desc.display_name.clone(),
                identity: desc.identity.clone(),
            };
        }
        if let Machine::Remote(device_id) = &desc.machine {
            return MachineMeta::Remote {
                device_id: device_id.clone(),
                display_name: desc.display_name.clone(),
                online: desc.remote_online.unwrap_or(false),
                muted: desc.remote_muted,
                can_chat: desc.remote_can_chat,
                identity: desc.identity.clone(),
                folded,
                frame,
            };
        }
        match &desc.entry {
            None => MachineMeta::Local {
                identity: desc.identity.clone(),
                folded,
                frame,
            },
            Some(entry) => MachineMeta::Cloud {
                entry: entry.clone(),
                identity: desc.identity.clone(),
                folded,
                frame,
            },
        }
    }

    fn append_directory_issue(
        builder: &mut LayoutBuilder,
        s: &Sessions,
        desc: &MachineDescriptor,
        cx: &App,
    ) {
        if let Some(message) = s.visible_directory_issue(&desc.machine, cx) {
            builder.push_row(
                format!("directory-issue:{}", desc.key),
                64.,
                SidebarRowKind::DirectoryIssue(message.to_owned()),
            );
        }
    }

    // ------------------------------------------------------------ Default (Tree)

    #[allow(clippy::too_many_arguments)]
    fn build_default_tree_layout(
        &self,
        s: &Sessions,
        machines: &[MachineDescriptor],
        active_hosted: Option<&str>,
        query: Option<&str>,
        row_stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        let mut builder = LayoutBuilder::new(ListMode::TREE, row_stride, heading_height)
            .with_rail_machines(machines.to_vec());
        let mut display_index = 0usize;
        let mut has_prev_block = false;
        let mut first_cloud = true;

        for desc in machines {
            let expanded = if desc.creating {
                false
            } else if desc.is_local() {
                query.is_some() || !self.local_folded
            } else if desc.is_remote() {
                query.is_some() || self.is_remote_expanded(s, &desc.key)
            } else {
                query.is_some() || self.is_cloud_expanded(s, &desc.key, active_hosted)
            };
            let frame = self
                .motion
                .frame(&format!("machine:{}", desc.key), expanded);
            let matches_query = query.is_none()
                || if desc.creating {
                    query.is_some_and(|q| {
                        desc.display_name
                            .to_lowercase()
                            .contains(&q.to_lowercase())
                    })
                } else {
                    self.machine_has_matching_content(s, &desc.machine, query)
                };
            if !matches_query {
                continue;
            }
            let folded = (!desc.creating && !expanded).then_some(desc.summary);
            let machine_idx = builder.push_machine(Self::machine_meta_for(desc, folded, frame));
            let top_pad = if has_prev_block { MACHINE_GAP } else { TOP_PAD };
            let heading_top = builder.cursor_y() + top_pad;
            let first_cloud_section = !desc.is_local() && first_cloud;
            if !desc.is_local() {
                first_cloud = false;
            }
            builder.push_row(
                format!("machine:{}", desc.key),
                top_pad + heading_height,
                SidebarRowKind::MachineHeading {
                    machine_idx,
                    top_pad,
                    first_cloud_section,
                },
            );
            if expanded {
                Self::append_directory_issue(&mut builder, s, desc, cx);
            }
            let open = if desc.creating {
                false
            } else if desc.is_remote() {
                expanded && self.append_path_groups(
                    &mut builder, s, desc, CardRowStyle::Standard, row_stride, query, &mut display_index, cx,
                )
            } else {
                let chats_key = if desc.is_local() {
                    "chats".to_owned()
                } else {
                    format!("cloud-chats-{}", desc.key)
                };
                self.append_tree_machine_body(
                    &mut builder,
                    s,
                    &desc.machine,
                    &desc.key,
                    &chats_key,
                    expanded,
                    frame,
                    query,
                    &mut display_index,
                    row_stride,
                )
            };
            builder.push_block(MachineBlockSpan {
                machine_idx,
                heading_top,
                bottom: builder.cursor_y(),
                open,
            });
            has_prev_block = true;
        }

        if let Some(failed) = self.cloud_status_banner_state(machines, active_hosted, query, cx) {
            let top_pad = if has_prev_block { MACHINE_GAP } else { TOP_PAD };
            builder.push_row(
                if failed {
                    "cloud:failed".into()
                } else {
                    "cloud:loading".into()
                },
                top_pad + heading_height,
                SidebarRowKind::CloudStatusBanner { failed, top_pad },
            );
        }

        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_bottom_pad();
        builder.finish()
    }

    // ------------------------------------------------------------ Scheme H & I: ComputerRail & ComputerGrid

    #[allow(clippy::too_many_arguments)]
    fn build_selected_machine_layout(
        &self,
        mode: ListMode,
        style: CardRowStyle,
        s: &Sessions,
        machines: &[MachineDescriptor],
        query: Option<&str>,
        stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        let target_machine = s.active_machine();
        let mut builder =
            LayoutBuilder::new(mode, stride, heading_height).with_rail_machines(machines.to_vec());
        let mut display_index = 0usize;

        // GPUI starts painting at the first visible item. A spacer (unlike
        // top padding) keeps the previous row alive until it fully fades.
        if mode.under_controls {
            builder.push_row("list:top-pad".into(), edges::TOP, SidebarRowKind::TopPad);
        }
        if let Some(desc) = machines.iter().find(|d| d.machine == target_machine) {
            Self::append_directory_issue(&mut builder, s, desc, cx);
            if mode.group_heading.is_some()
                && (desc.is_local() || self.has_remote_projects(s, desc, cx))
            {
                return self.grouped_layout(builder, s, query, style, stride, desc, cx);
            }
            let paths = self.append_path_groups(
                &mut builder,
                s,
                desc,
                style,
                stride,
                query,
                &mut display_index,
                cx,
            );
            if !self.view.groups_by_path() {
                let chats_key = format!("rail-chats-{}", desc.key);
                let align_to_machine = !mode.rail;
                let empty_indent = if align_to_machine {
                    SECTION_ICON_ALIGN_INSET
                } else {
                    0.
                };
                if !paths {
                    self.append_section_machine_body(
                        &mut builder,
                        s,
                        &desc.machine,
                        &desc.key,
                        &chats_key,
                        style,
                        stride,
                        align_to_machine,
                        empty_indent,
                        false,
                        query,
                        &mut display_index,
                    );
                }
            } else if !desc.is_remote() {
                let spaces: Vec<_> = s.library().session_groups_of(&desc.machine).cloned().collect();
                let saved = self.append_spaces(
                    &mut builder,
                    s,
                    &spaces,
                    style,
                    stride,
                    0.,
                    0.,
                    true,
                    query,
                    &mut display_index,
                );
                if !paths && !saved && query.is_none() {
                    builder.push_row(
                        format!("machine-empty:{}", desc.key),
                        SPACE_EMPTY_HEIGHT,
                        SidebarRowKind::EmptyMachine {
                            machine: desc.machine.clone(),
                            key: desc.key.clone(),
                            indent: 0.,
                        },
                    );
                }
            }
        }

        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_bottom_pad();
        builder.finish()
    }

    // ------------------------------------------------------------ Scheme E & E2: Machine Sections

    #[allow(clippy::too_many_arguments)]
    fn build_machine_sections_layout(
        &self,
        mode: ListMode,
        row_style: CardRowStyle,
        s: &Sessions,
        machines: &[MachineDescriptor],
        active_hosted: Option<&str>,
        query: Option<&str>,
        card_stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        let mut builder = LayoutBuilder::new(mode, card_stride, heading_height)
            .with_rail_machines(machines.to_vec());
        let mut display_index = 0usize;
        let mut has_prev_block = false;
        let mut first_cloud = true;

        let devices = self.sidebar_computers(cx);
        let active = s.active_machine();
        let mut after_active = false;
        for desc in machines {
            let selected = devices && desc.machine == active;
            // The device list retains every heading, including idle and offline
            // computers. Searching temporarily opens matching groups.
            let show_chats = if devices {
                !desc.creating && (selected || query.is_some())
            } else {
                self.overview
            };
            let overview_cards = show_chats.then(|| {
                self.overview_cards(s, &desc.machine, cx)
                    .into_iter()
                    .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
                    .collect::<Vec<_>>()
            });
            if (!devices || query.is_some())
                && overview_cards
                    .as_ref()
                    .is_some_and(|cards| cards.is_empty())
            {
                continue;
            }
            let expanded = if desc.creating {
                false
            } else if devices {
                show_chats
            } else if query.is_some() || self.overview {
                true
            } else if desc.is_local() {
                !self.local_folded
            } else if desc.is_remote() {
                self.is_remote_expanded(s, &desc.key)
            } else {
                self.is_cloud_expanded(s, &desc.key, active_hosted)
            };
            let matches_query = query.is_none()
                || if desc.creating {
                    query.is_some_and(|q| {
                        desc.display_name
                            .to_lowercase()
                            .contains(&q.to_lowercase())
                    })
                } else {
                    self.machine_has_matching_content(s, &desc.machine, query)
                };
            if !matches_query {
                continue;
            }
            let frame = motion::DisclosureFrame {
                openness: if expanded { 1. } else { 0. },
                animating: false,
                closing_ghost: false,
            };
            let folded = (!desc.creating && !expanded).then_some(desc.summary);
            let machine_idx = builder.push_machine(Self::machine_meta_for(desc, folded, frame));
            let top_pad = if devices {
                if after_active {
                    visuals::spacing().normal
                } else {
                    0.
                }
            } else if has_prev_block {
                SECTION_GAP
            } else {
                SECTION_TOP_PAD
            };
            after_active = selected;
            let heading_top = builder.cursor_y() + top_pad;
            let first_cloud_section = !desc.is_local() && first_cloud;
            if !desc.is_local() {
                first_cloud = false;
            }
            builder.push_row(
                format!("section-machine:{}", desc.key),
                top_pad + heading_height,
                SidebarRowKind::SectionMachineHeading {
                    machine_idx,
                    top_pad,
                    first_cloud_section,
                    show_divider: has_prev_block && !self.overview && !devices,
                    connecting: desc.connecting,
                },
            );
            if expanded && !self.overview {
                Self::append_directory_issue(&mut builder, s, desc, cx);
            }
            let open = if let Some(cards) = overview_cards {
                // Unsent drafts are deliberately absent from saved history.
                if selected && query.is_none() && Self::device_draft(s, desc) {
                    builder.push_row(
                        format!("device-draft:{}", desc.key),
                        card_stride,
                        SidebarRowKind::DeviceDraft,
                    );
                }
                for card in cards {
                    builder.push_row(
                        format!("card:{}", card.id),
                        card_stride,
                        SidebarRowKind::Card {
                            card_id: card.id.clone(),
                            place: card.place(),
                            display_index,
                            style: row_style,
                            indent: if devices { BODY_INSET } else { 0. },
                            subtitle: None,
                        },
                    );
                    display_index += 1;
                }
                true
            } else if desc.is_remote() {
                expanded
                    && self.append_path_groups(
                        &mut builder,
                        s,
                        desc,
                        row_style,
                        card_stride,
                        query,
                        &mut display_index,
                        cx,
                    )
            } else if expanded {
                let chats_key = format!("section-chats-{}", desc.key);
                let empty_indent =
                    if row_style == CardRowStyle::TwoLine && self.hide_computer_logo(cx) {
                        SECTION_ICON_ALIGN_INSET
                            + TWO_LINE_COMPACT_DOT_SLOT
                            + TWO_LINE_COMPACT_GAP
                    } else {
                        BODY_INSET
                    };
                self.append_section_machine_body(
                    &mut builder,
                    s,
                    &desc.machine,
                    &desc.key,
                    &chats_key,
                    row_style,
                    card_stride,
                    true,
                    empty_indent,
                    self.section_preview_cap(cx),
                    query,
                    &mut display_index,
                )
            } else {
                false
            };
            builder.push_block(MachineBlockSpan {
                machine_idx,
                heading_top,
                bottom: builder.cursor_y(),
                open,
            });
            has_prev_block = true;
        }

        if let Some(failed) = self.cloud_status_banner_state(machines, active_hosted, query, cx) {
            let top_pad = if has_prev_block {
                SECTION_GAP
            } else {
                SECTION_TOP_PAD
            };
            builder.push_row(
                if failed {
                    "cloud:failed".into()
                } else {
                    "cloud:loading".into()
                },
                top_pad + heading_height,
                SidebarRowKind::CloudStatusBanner { failed, top_pad },
            );
        }

        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_bottom_pad();
        builder.finish()
    }

    /// Saved groups stay peers of path groups. A chat belongs to one list only.
    #[allow(clippy::too_many_arguments)]
    fn append_spaces(
        &self,
        builder: &mut LayoutBuilder,
        s: &Sessions,
        spaces: &[SessionGroup],
        row_style: CardRowStyle,
        card_stride: f32,
        section_indent: f32,
        empty_indent: f32,
        flat: bool,
        query: Option<&str>,
        display_index: &mut usize,
    ) -> bool {
        let mut shown_spaces = false;

        for space in spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = self.visible_rows(s, &place);
            let cards: Vec<&Card> = all
                .iter()
                .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
                .collect();
            if query.is_some() && cards.is_empty() {
                continue;
            }
            shown_spaces = true;
            let folded = space.folded && query.is_none();
            let space_frame = self.motion.frame(&format!("space:{}", space.id), !folded);
            builder.push_row(
                format!("space-heading:{}", space.id),
                builder.group_heading_height(),
                SidebarRowKind::SpaceHeading {
                    space_id: space.id.clone(),
                    machine: space.machine.clone(),
                    name: space.name.clone(),
                    folded,
                    summary: Self::summary(s, &all),
                    frame: space_frame,
                    indent: section_indent,
                },
            );
            if folded && !space_frame.closing_ghost {
                continue;
            }
            let start = builder.row_len();
            if all.is_empty() {
                builder.push_row(
                    format!("space-empty:{}", space.id),
                    SPACE_EMPTY_HEIGHT,
                    SidebarRowKind::EmptySpace {
                        place: place.clone(),
                        space_id: space.id.clone(),
                        indent: empty_indent + SPACE_BODY_INSET,
                    },
                );
            }
            for card in cards {
                let idx = *display_index;
                *display_index += 1;
                builder.push_row(
                    format!("card:{}", card.id),
                    card_stride,
                    SidebarRowKind::Card {
                        card_id: card.id.clone(),
                        place: place.clone(),
                        display_index: idx,
                        style: row_style,
                        indent: if flat { 0. } else { SPACE_BODY_INSET },
                        subtitle: None,
                    },
                );
            }
            builder.reveal_since(start, space_frame);
        }

        shown_spaces
    }

    /// Other presets can still put a capped loose-chat section after Spaces.
    #[allow(clippy::too_many_arguments)]
    fn append_section_machine_body(
        &self,
        builder: &mut LayoutBuilder,
        s: &Sessions,
        machine: &Machine,
        machine_key: &str,
        chats_key: &str,
        row_style: CardRowStyle,
        card_stride: f32,
        align_to_machine: bool,
        empty_indent: f32,
        cap_loose_cards: bool,
        query: Option<&str>,
        display_index: &mut usize,
    ) -> bool {
        let spaces: Vec<SessionGroup> = s.library().session_groups_of(machine).cloned().collect();
        let section_indent = if align_to_machine {
            SECTION_ICON_ALIGN_INSET
        } else {
            0.
        };
        let shown_spaces = self.append_spaces(
            builder,
            s,
            &spaces,
            row_style,
            card_stride,
            section_indent,
            empty_indent,
            false,
            query,
            display_index,
        );
        let loose = Place::loose(machine.clone());
        let cards: Vec<Card> = self
            .visible_rows(s, &loose)
            .into_iter()
            .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
            .collect();
        let chats_heading = match query {
            Some(_) => shown_spaces && !cards.is_empty(),
            None => !machine.is_remote() || !spaces.is_empty(),
        };
        if chats_heading {
            builder.push_row(
                format!("chats-heading:{chats_key}"),
                SUBHEADING_HEIGHT,
                SidebarRowKind::ChatsHeading {
                    machine: machine.clone(),
                    key: chats_key.to_owned(),
                    indent: section_indent,
                },
            );
        }

        let user_expanded = self.section_expanded.contains(machine_key);
        let active_in_tail = s.shown().is_some_and(|shown_id| {
            cards
                .iter()
                .skip(SECTION_PREVIEW_LIMIT)
                .any(|c| c.id == shown_id)
        });
        let can_cap = cap_loose_cards && query.is_none() && cards.len() > SECTION_PREVIEW_LIMIT;
        let show_all = !can_cap || user_expanded || active_in_tail;
        let visible_cards = if show_all {
            &cards[..]
        } else {
            &cards[..SECTION_PREVIEW_LIMIT]
        };

        for card in visible_cards {
            let idx = *display_index;
            *display_index += 1;
            builder.push_row(
                format!("card:{}", card.id),
                card_stride,
                SidebarRowKind::Card {
                    card_id: card.id.clone(),
                    place: loose.clone(),
                    display_index: idx,
                    style: row_style,
                    indent: 0.,
                    subtitle: None,
                },
            );
        }

        if can_cap {
            let hidden_count = cards.len().saturating_sub(SECTION_PREVIEW_LIMIT);
            builder.push_row(
                format!("show-more:{machine_key}"),
                SHOW_MORE_HEIGHT,
                SidebarRowKind::ShowMore {
                    machine_key: machine_key.to_owned(),
                    expanded: show_all,
                    hidden_count,
                    indent: 0.,
                },
            );
        }

        let has_content = shown_spaces || !cards.is_empty();
        if !has_content && query.is_none() {
            builder.push_row(
                format!("machine-empty:{machine_key}"),
                SPACE_EMPTY_HEIGHT,
                SidebarRowKind::EmptyMachine {
                    machine: machine.clone(),
                    key: machine_key.to_owned(),
                    indent: empty_indent,
                },
            );
        }
        has_content
    }
}
