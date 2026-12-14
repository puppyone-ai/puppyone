//! Flat virtualized layout model and deterministic same-frame sticky-header
//! math for [`AgentSidebar`].
//!
//! Built only when sidebar data, fold state, search query, density, or a
//! disclosure animation changes — never while scrolling. Every row carries an
//! exact precomputed `top` and `height` so `gpui::list` virtualizes off-screen
//! rows and [`SidebarLayout::pinned_machine`] resolves the sticky machine
//! header and push-out offset in O(machines) on the exact same frame with zero
//! `canvas` probes and zero 1-frame lag.
use super::model::MachineDescriptor;
use super::*;
use po_ui_templates::sidebar::Source;

/// Derived from the view's data requirements, never from a package/file name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ListMode {
    pub source: Source,
    pub rail: bool,
    pub two_line: bool,
}
impl ListMode {
    pub const TREE: Self = Self {
        source: Source::MachineTree,
        rail: false,
        two_line: false,
    };
    pub fn aligns_with_machine(self) -> bool {
        !self.rail && self.source != Source::MachineTree && !self.two_line
    }
}

/// Vertical breathing room above the first computer heading in `Default`.
pub(super) const TOP_PAD: f32 = 8.;
/// Tighter vertical breathing room below `New chat` in `MachineSections` and `TwoLine`.
pub(super) const SECTION_TOP_PAD: f32 = 4.;
/// Vertical breathing room below the last row.
pub(super) const BOTTOM_PAD: f32 = 12.;
/// Vertical breathing room between consecutive computer blocks.
pub(super) const MACHINE_GAP: f32 = 14.;
/// Compact vertical breathing room between computer sections in experimental
/// section modes (`4px` above + `1px` faint hairline divider + `4px` below).
pub(super) const SECTION_GAP: f32 = 9.;
/// Maximum loose cards shown per computer section before "N more" in
/// `MachineSections` and `TwoLine`.
pub(super) const SECTION_PREVIEW_LIMIT: usize = 3;
/// Height of the inline "N more" / "Show less" toggle row.
pub(super) const SHOW_MORE_HEIGHT: f32 = 26.;

/// Compact heading height for computer section headings (`30px` at Medium scale)
/// so collapsed computers stay tight and avoid the tall ladder feel.
pub(super) fn section_heading_height() -> f32 {
    (theme::control() - 2.).max(26.)
}

/// Height of one two-line card row (`TwoLine`), scaling cleanly with the active
/// typography scale (`18 + 16 + 1 + 12 = 47px` inner + `2px` outer margin at Medium).
pub(super) fn two_line_row_height() -> f32 {
    (theme::ty().left.line_height + (theme::ty().left.meta + 4.) + 1. + 12. + 2.).round()
}

/// Visual layout style of one sidebar card row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CardRowStyle {
    /// Existing single-line row: leading 16px `card_mark` + title + status.
    #[default]
    Standard,
    /// Two-line row for `TwoLine` view (and `ComputerRail` two-line sub-option):
    /// subtle leading status dot + title on line 1; icon-only provider logo(s)
    /// followed immediately by relative time / date on line 2.
    TwoLine,
}

/// Which ends of a 1px vertical indent guide are inset on a flat virtualized
/// row so consecutive rows join into one continuous tree guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GuideCap {
    /// Continues cleanly from top edge to bottom edge.
    Middle,
    /// First child row under its heading (`top: 2px`).
    First,
    /// Last child row under its heading (`bottom: 4px`).
    Last,
    /// Only child row under its heading (`top: 2px, bottom: 4px`).
    Only,
}

#[derive(Clone, Debug)]
pub(super) struct GuideLine {
    pub cap: GuideCap,
    /// Only the first live row of a group carries the group's guide selector.
    pub selector: Option<String>,
}

/// What a folded heading sums up: its total listed cards, most pressing mark,
/// and per-status counts for compact folded status chips.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Summary {
    pub count: usize,
    pub mark: Option<Mark>,
    pub running: usize,
    pub waiting: usize,
    pub failed: usize,
    pub unread: usize,
}

/// Cached metadata for one computer heading so both its inline row and the
/// sticky header overlay render without re-sorting cloud entries or re-resolving
/// computer identities.
// One per computer heading, built once per layout; boxing buys nothing here.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub(super) enum MachineMeta {
    Local {
        identity: ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
    },
    Cloud {
        entry: CloudEntry,
        identity: ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
    },
    Remote {
        device_id: String,
        display_name: SharedString,
        online: bool,
        muted: bool,
        can_chat: bool,
        identity: ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
    },
    /// A brand-new Cloud Computer still being created & provisioned: shown in
    /// loading/"Creating…" state and non-interactive until it reaches `Live`.
    Creating {
        key: String,
        display_name: SharedString,
        identity: ComputerIdentity,
    },
}

/// Exact unscrolled vertical span of one computer block in list coordinates.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MachineBlockSpan {
    pub machine_idx: usize,
    /// Unscrolled Y where this machine's visible heading starts (after `top_pad`).
    pub heading_top: f32,
    /// Unscrolled Y where this machine's last visible child row ends.
    pub bottom: f32,
    /// Only open blocks with visible content pin at the top.
    pub open: bool,
}

/// One flat virtualized row rendered by `gpui::list`.
#[derive(Clone)]
pub(super) struct SidebarRow {
    pub key: String,
    pub top: f32,
    pub height: f32,
    pub machine_guide: Option<GuideLine>,
    pub space_guide: Option<GuideLine>,
    pub kind: SidebarRowKind,
}

#[derive(Clone)]
pub(super) enum SidebarRowKind {
    MachineHeading {
        machine_idx: usize,
        top_pad: f32,
        first_cloud_section: bool,
    },
    /// Clean section heading for `MachineSections` and `TwoLine`
    /// (same `ComputerMark` & name tone, without tree guides or sleeping/live text).
    SectionMachineHeading {
        machine_idx: usize,
        top_pad: f32,
        first_cloud_section: bool,
        show_divider: bool,
        connecting: bool,
    },
    CloudStatusBanner {
        failed: bool,
        top_pad: f32,
    },
    SpaceHeading {
        space_id: String,
        machine: Machine,
        name: String,
        folded: bool,
        summary: Summary,
        frame: motion::DisclosureFrame,
        indent: f32,
    },
    ChatsHeading {
        machine: Machine,
        key: String,
        indent: f32,
    },
    Card {
        card_id: String,
        place: Place,
        display_index: usize,
        style: CardRowStyle,
        indent: f32,
        subtitle: Option<SharedString>,
    },
    /// Inline "More (N)" / "Show less" toggle at the bottom of a capped machine section.
    ShowMore {
        machine_key: String,
        expanded: bool,
        hidden_count: usize,
        indent: f32,
    },
    EmptySpace {
        place: Place,
        space_id: String,
        indent: f32,
    },
    EmptyMachine {
        machine: Machine,
        key: String,
        indent: f32,
    },
    /// Temporary clipped wrapper used strictly during a computer's 220ms
    /// expand/collapse transition; flattens into virtualized rows once settled.
    AnimatedMachineBody {
        key: String,
        machine: Machine,
        chats_key: String,
        natural_height: f32,
        frame: motion::DisclosureFrame,
        start_index: usize,
    },
    /// Temporary clipped wrapper used strictly during a Space's 220ms
    /// expand/collapse transition; flattens into virtualized rows once settled.
    AnimatedSpaceBody {
        space_id: String,
        machine: Machine,
        natural_height: f32,
        frame: motion::DisclosureFrame,
        start_index: usize,
    },
    NoMatches,
    BottomPad,
}

/// Complete cached flat snapshot of the sidebar list.
#[derive(Default)]
pub(super) struct SidebarLayout {
    pub mode: ListMode,
    pub rows: Vec<SidebarRow>,
    pub machines: Vec<MachineMeta>,
    /// Resolved computers in sidebar display order (used by `ComputerRail` and
    /// section status rendering without re-resolving on every paint).
    pub rail_machines: Vec<MachineDescriptor>,
    pub blocks: Vec<MachineBlockSpan>,
    pub row_keys: Vec<(String, u32)>,
    pub total_height: f32,
    pub row_stride: f32,
    pub heading_height: f32,
}

impl SidebarLayout {
    /// Returns `(machine_idx, push_y)` for the open computer block whose
    /// heading has scrolled past the viewport top while its rows remain in
    /// view. Computed directly from GPUI's already-clamped `ListOffset` in the
    /// exact same frame — zero lag, zero overshoot, zero top flicker.
    pub(super) fn pinned_machine(&self, top: ListOffset) -> Option<(usize, f32)> {
        let scroll_y = match self.rows.get(top.item_ix) {
            Some(row) => row.top + f32::from(top.offset_in_item),
            None => self.total_height,
        };
        self.pinned_at_scroll_y(scroll_y)
    }

    pub(super) fn pinned_at_scroll_y(&self, scroll_y: f32) -> Option<(usize, f32)> {
        if scroll_y <= 0.5 {
            return None;
        }
        for block in &self.blocks {
            if block.open && scroll_y > block.heading_top + 0.5 && block.bottom > scroll_y {
                let room = block.bottom - scroll_y - self.heading_height;
                return Some((block.machine_idx, room.min(0.)));
            }
        }
        None
    }
}

/// Incrementally reconciles `list_state` to match `next` row keys/heights while
/// preserving scroll position and cached measurements across unchanged prefix
/// and suffix ranges.
pub(super) fn sync_list_state(
    list_state: &ListState,
    prev: &[(String, u32)],
    next: &[(String, u32)],
) {
    if prev == next && list_state.item_count() == next.len() {
        return;
    }
    if list_state.item_count() != prev.len() {
        list_state.reset(next.len());
        return;
    }
    let common_prefix = prev
        .iter()
        .zip(next.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let prev_rem = prev.len() - common_prefix;
    let next_rem = next.len() - common_prefix;
    let common_suffix = prev[common_prefix..]
        .iter()
        .rev()
        .zip(next[common_prefix..].iter().rev())
        .take(prev_rem.min(next_rem))
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = prev.len() - common_suffix;
    let new_count = next.len() - common_prefix - common_suffix;
    list_state.splice(common_prefix..old_end, new_count);
}

/// Helper for assembling rows with monotonic `top` coordinates and post-pass
/// continuous vertical guide caps.
pub(super) struct LayoutBuilder {
    mode: ListMode,
    rows: Vec<SidebarRow>,
    machines: Vec<MachineMeta>,
    rail_machines: Vec<MachineDescriptor>,
    blocks: Vec<MachineBlockSpan>,
    cursor_y: f32,
    row_stride: f32,
    heading_height: f32,
}

impl LayoutBuilder {
    pub(super) fn new(mode: ListMode, row_stride: f32, heading_height: f32) -> Self {
        Self {
            mode,
            rows: Vec::new(),
            machines: Vec::new(),
            rail_machines: Vec::new(),
            blocks: Vec::new(),
            cursor_y: 0.,
            row_stride,
            heading_height,
        }
    }

    pub(super) fn with_rail_machines(mut self, rail_machines: Vec<MachineDescriptor>) -> Self {
        self.rail_machines = rail_machines;
        self
    }

    pub(super) fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    pub(super) fn row_len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn push_machine(&mut self, meta: MachineMeta) -> usize {
        let idx = self.machines.len();
        self.machines.push(meta);
        idx
    }

    pub(super) fn push_block(&mut self, span: MachineBlockSpan) {
        self.blocks.push(span);
    }

    pub(super) fn push_row(&mut self, key: String, height: f32, kind: SidebarRowKind) -> usize {
        let idx = self.rows.len();
        let top = self.cursor_y;
        self.cursor_y += height;
        self.rows.push(SidebarRow {
            key,
            top,
            height,
            machine_guide: None,
            space_guide: None,
            kind,
        });
        idx
    }

    /// Assigns continuous vertical machine guide caps across `start..end`.
    pub(super) fn mark_machine_guides(&mut self, start: usize, end: usize, machine_key: &str) {
        if start >= end {
            return;
        }
        let selector = format!("agent-sidebar-guide-{machine_key}");
        for idx in start..end {
            let cap = cap_for(idx, start, end);
            self.rows[idx].machine_guide = Some(GuideLine {
                cap,
                selector: (idx == start).then(|| selector.clone()),
            });
        }
    }

    /// Assigns continuous vertical Space guide caps across `start..end`.
    pub(super) fn mark_space_guides(&mut self, start: usize, end: usize, space_id: &str) {
        if start >= end {
            return;
        }
        let selector = format!("agent-sidebar-space-guide-{space_id}");
        for idx in start..end {
            let cap = cap_for(idx, start, end);
            self.rows[idx].space_guide = Some(GuideLine {
                cap,
                selector: (idx == start).then(|| selector.clone()),
            });
        }
    }

    pub(super) fn finish(self) -> SidebarLayout {
        let row_keys = self
            .rows
            .iter()
            .map(|row| (row.key.clone(), (row.height * 10.).round().max(0.) as u32))
            .collect();
        SidebarLayout {
            mode: self.mode,
            rows: self.rows,
            machines: self.machines,
            rail_machines: self.rail_machines,
            blocks: self.blocks,
            row_keys,
            total_height: self.cursor_y,
            row_stride: self.row_stride,
            heading_height: self.heading_height,
        }
    }
}

fn cap_for(idx: usize, start: usize, end: usize) -> GuideCap {
    match (idx == start, idx + 1 == end) {
        (true, true) => GuideCap::Only,
        (true, false) => GuideCap::First,
        (false, true) => GuideCap::Last,
        (false, false) => GuideCap::Middle,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn sample_layout() -> SidebarLayout {
        const TEST_HEADING_HEIGHT: f32 = 28.;
        let mut b = LayoutBuilder::new(ListMode::TREE, 30., TEST_HEADING_HEIGHT);
        let m0 = b.push_machine(MachineMeta::Local {
            identity: ComputerIdentity::local_default(),
            folded: None,
            frame: motion::DisclosureFrame {
                openness: 1.,
                animating: false,
                closing_ghost: false,
            },
        });
        // First machine: top_pad = 8, heading = 28 -> heading_top = 8, body 36..156
        b.push_row(
            "m:local".into(),
            TOP_PAD + TEST_HEADING_HEIGHT,
            SidebarRowKind::MachineHeading {
                machine_idx: m0,
                top_pad: TOP_PAD,
                first_cloud_section: false,
            },
        );
        for i in 0..4 {
            b.push_row(
                format!("c:{i}"),
                30.,
                SidebarRowKind::Card {
                    card_id: format!("card-{i}"),
                    place: Place::loose(Machine::Local),
                    display_index: i,
                    style: CardRowStyle::Standard,
                    indent: BODY_INSET,
                    subtitle: None,
                },
            );
        }
        b.push_block(MachineBlockSpan {
            machine_idx: m0,
            heading_top: TOP_PAD,
            bottom: b.cursor_y(),
            open: true,
        });

        let m1 = b.push_machine(MachineMeta::Local {
            identity: ComputerIdentity::local_default(),
            folded: None,
            frame: motion::DisclosureFrame {
                openness: 1.,
                animating: false,
                closing_ghost: false,
            },
        });
        let m1_heading_top = b.cursor_y() + MACHINE_GAP;
        b.push_row(
            "m:cloud".into(),
            MACHINE_GAP + TEST_HEADING_HEIGHT,
            SidebarRowKind::MachineHeading {
                machine_idx: m1,
                top_pad: MACHINE_GAP,
                first_cloud_section: true,
            },
        );
        for i in 0..4 {
            b.push_row(
                format!("c2:{i}"),
                30.,
                SidebarRowKind::Card {
                    card_id: format!("card2-{i}"),
                    place: Place::loose(Machine::Local),
                    display_index: 4 + i,
                    style: CardRowStyle::Standard,
                    indent: BODY_INSET,
                    subtitle: None,
                },
            );
        }
        b.push_block(MachineBlockSpan {
            machine_idx: m1,
            heading_top: m1_heading_top,
            bottom: b.cursor_y(),
            open: true,
        });
        b.finish()
    }

    #[test]
    fn sticky_header_never_flickers_at_top_and_pushes_out_cleanly() {
        let layout = sample_layout();
        // At rest (0px) and while gliding through the 8px top padding: never pinned.
        assert_eq!(layout.pinned_at_scroll_y(0.), None);
        assert_eq!(layout.pinned_at_scroll_y(4.), None);
        assert_eq!(layout.pinned_at_scroll_y(8.), None);
        assert_eq!(layout.pinned_at_scroll_y(8.4), None);

        // Once heading crosses y = 0: pinned flush at push = 0.
        assert_eq!(layout.pinned_at_scroll_y(9.), Some((0, 0.)));
        assert_eq!(layout.pinned_at_scroll_y(128.), Some((0, 0.)));

        // Approaching block 0 bottom (156): smoothly pushes upward from 0 -> -28.
        assert_eq!(layout.pinned_at_scroll_y(138.), Some((0, -10.)));
        assert_eq!(layout.pinned_at_scroll_y(155.), Some((0, -27.)));

        // Past block 0 bottom, inside 14px gap before block 1 heading (170): unpinned.
        assert_eq!(layout.pinned_at_scroll_y(156.), None);
        assert_eq!(layout.pinned_at_scroll_y(170.), None);

        // Once block 1 heading crosses y = 0: block 1 pins cleanly at push = 0.
        assert_eq!(layout.pinned_at_scroll_y(171.), Some((1, 0.)));
    }
}
