//! Layout strategy builders for [`AgentSidebar`].
//!
//! Each experimental [`LeftSidebarLayout`] strategy compiles the shared
//! [`MachineDescriptor`] view model and [`Sessions`] store into the same flat
//! virtualized [`SidebarLayout`] consumed by `gpui::list`:
//! - [`LeftSidebarLayout::ComputerGrid`] (default): Scheme I — 2-column computer
//!   tile grid on top + selected computer's chat list below.
//! - [`LeftSidebarLayout::Tree`]: computer tree with vertical indent guides,
//!   Spaces, and 220ms disclosure animations.
//! - [`LeftSidebarLayout::ComputerRail`]: Scheme H — minimal vertical computer
//!   logo rail on the left + selected computer's chat list on the right.
//! - [`LeftSidebarLayout::MachineSections`]: Scheme E — clean computer sections
//!   without vertical indent guides, up to 3 preview cards + inline "More (N)".
//! - [`LeftSidebarLayout::TwoLine`]: Scheme E2 — clean computer sections
//!   without vertical indent guides + two-line chat rows (logo-only provider mark).
use super::layout::{
    BOTTOM_PAD, CardRowStyle, LayoutBuilder, MACHINE_GAP, MachineBlockSpan, MachineMeta,
    SECTION_GAP, SECTION_PREVIEW_LIMIT, SECTION_TOP_PAD, SHOW_MORE_HEIGHT, SidebarLayout,
    SidebarRowKind, Summary, TOP_PAD, two_line_row_height,
};
use super::model::MachineDescriptor;
use super::*;
use crate::features::settings::LeftSidebarLayout;

impl AgentSidebar {
    /// Routes layout construction according to the active experimental
    /// [`LeftSidebarLayout`] flag.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_layout_for_mode(
        &self,
        mode: LeftSidebarLayout,
        s: &Sessions,
        machines: &[MachineDescriptor],
        active_hosted: Option<&str>,
        query: Option<&str>,
        row_stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        match mode {
            LeftSidebarLayout::Tree => self.build_default_tree_layout(
                s,
                machines,
                active_hosted,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            LeftSidebarLayout::ComputerRail => self.build_selected_machine_layout(
                LeftSidebarLayout::ComputerRail,
                self.rail_two_line(cx),
                s,
                machines,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            LeftSidebarLayout::ComputerGrid => self.build_selected_machine_layout(
                LeftSidebarLayout::ComputerGrid,
                self.grid_two_line(cx),
                s,
                machines,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            LeftSidebarLayout::MachineSections => self.build_machine_sections_layout(
                mode,
                CardRowStyle::Standard,
                s,
                machines,
                active_hosted,
                query,
                row_stride,
                heading_height,
                cx,
            ),
            LeftSidebarLayout::TwoLine => self.build_machine_sections_layout(
                mode,
                CardRowStyle::TwoLine,
                s,
                machines,
                active_hosted,
                query,
                two_line_row_height(),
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
        let mut builder = LayoutBuilder::new(LeftSidebarLayout::Tree, row_stride, heading_height)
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
            let open = if desc.creating {
                false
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
        builder.push_row("list:bottom-pad".into(), BOTTOM_PAD, SidebarRowKind::BottomPad);
        builder.finish()
    }

    // ------------------------------------------------------------ Scheme H & I: ComputerRail & ComputerGrid

    #[allow(clippy::too_many_arguments)]
    fn build_selected_machine_layout(
        &self,
        mode: LeftSidebarLayout,
        two_line: bool,
        s: &Sessions,
        machines: &[MachineDescriptor],
        query: Option<&str>,
        single_stride: f32,
        heading_height: f32,
        _cx: &Context<Self>,
    ) -> SidebarLayout {
        let target_machine = self.effective_rail_machine(machines);
        let (style, stride) = if two_line {
            (CardRowStyle::TwoLine, two_line_row_height())
        } else {
            (CardRowStyle::Standard, single_stride)
        };
        let mut builder = LayoutBuilder::new(mode, stride, heading_height)
            .with_rail_machines(machines.to_vec());
        let mut display_index = 0usize;

        if let Some(desc) = machines.iter().find(|d| d.machine == target_machine) {
            let chats_key = format!("rail-chats-{}", desc.key);
            let align_to_machine = mode == LeftSidebarLayout::ComputerGrid;
            let empty_indent = if align_to_machine {
                SECTION_ICON_ALIGN_INSET
            } else {
                0.
            };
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

        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_row("list:bottom-pad".into(), BOTTOM_PAD, SidebarRowKind::BottomPad);
        builder.finish()
    }

    // ------------------------------------------------------------ Scheme E & E2: Machine Sections

    #[allow(clippy::too_many_arguments)]
    fn build_machine_sections_layout(
        &self,
        mode: LeftSidebarLayout,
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

        for desc in machines {
            let expanded = if desc.creating {
                false
            } else if query.is_some() {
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
            let top_pad = if has_prev_block {
                SECTION_GAP
            } else {
                SECTION_TOP_PAD
            };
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
                    show_divider: has_prev_block,
                    connecting: desc.connecting,
                },
            );
            let open = if expanded {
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
        builder.push_row("list:bottom-pad".into(), BOTTOM_PAD, SidebarRowKind::BottomPad);
        builder.finish()
    }

    /// Appends one computer's Spaces and cards cleanly without vertical indent
    /// guides (shared by `ComputerRail` single-machine view, `MachineSections`,
    /// and `TwoLine`).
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
        let spaces: Vec<Space> = s.library().spaces_of(machine).cloned().collect();
        let mut shown_spaces = false;

        let section_indent = if align_to_machine {
            SECTION_ICON_ALIGN_INSET
        } else {
            0.
        };
        for space in &spaces {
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
            let space_frame = motion::DisclosureFrame {
                openness: if folded { 0. } else { 1. },
                animating: false,
                closing_ghost: false,
            };
            builder.push_row(
                format!("space-heading:{}", space.id),
                SUBHEADING_HEIGHT,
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
            if folded {
                continue;
            }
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
                        indent: SPACE_BODY_INSET,
                        subtitle: None,
                    },
                );
            }
        }

        let loose = Place::loose(machine.clone());
        let cards: Vec<Card> = self
            .visible_rows(s, &loose)
            .into_iter()
            .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
            .collect();
        let chats_heading = match query {
            Some(_) => shown_spaces && !cards.is_empty(),
            None => !spaces.is_empty(),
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
