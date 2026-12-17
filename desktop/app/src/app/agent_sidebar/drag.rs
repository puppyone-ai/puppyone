//! Fluid Apple-style sidebar drag-and-drop engine for [`AgentSidebar`]:
//!
//! 1. **Card reordering (`CardDrag`)**: zero borders, zero insertion lines, zero
//!    hover boxes. Vacates the dragged card's slot and smoothly glides sibling
//!    cards up/down (`165ms` ease) like Apple Home Screen / macOS list icons so
//!    you see the exact resulting arrangement live before dropping.
//! 2. **Chat header drag (`PaneDrag`)**:
//!    - **Center of another card**: quiet borderless neutral surface ->
//!      Apple-style double-pulse (`220ms` dwell + two crisp blinks) ->
//!      **spring-loads** (automatically switches the main canvas to that card
//!      while you keep holding the drag so you can glide onto the canvas and
//!      place the chat on any Left/Right/Top/Bottom split edge). Releasing early
//!      still performs a quick combine into that card.
//!    - **Between cards** (or on a Space / machine heading): cards physically
//!      slide apart smoothly to open a clean 1-row slot with zero blue lines or
//!      borders, extracting the session as a standalone card right there on drop.
use super::layout::{SidebarLayout, SidebarRowKind};
use crate::app::sessions::{CARD_SESSIONS, CardPlacement, Machine, PaneDragSource, Place};
use crate::ui::motion::{Timeline, disclosure_progress};
use std::{collections::HashMap, time::Duration};

/// Duration of smooth spatial card rearrangement slides (Apple-like responsive
/// glide without sluggishness).
pub(super) const SLIDE_DURATION: Duration = Duration::from_millis(165);

/// Edge band fraction (`25%` top / `25%` bottom) of a card row that opens a
/// between-cards slot when dragging a chat header (`PaneDrag`), leaving the
/// middle `50%` as the calm spring-load target.
const PANE_EDGE_FRACTION: f32 = 0.25;

/// Apple Spring-Loaded Folder / Rex dwell & double-pulse cadence:
/// `220ms` quiet hover -> Blink 1 (`80ms` on, `70ms` off) -> Blink 2 (`80ms` on,
/// `60ms` settle) -> fire `show_card` at `510ms`.
pub(super) const SPRING_DWELL: Duration = Duration::from_millis(220);
pub(super) const SPRING_PULSE_ON: Duration = Duration::from_millis(80);
pub(super) const SPRING_PULSE_OFF: Duration = Duration::from_millis(70);
pub(super) const SPRING_SETTLE: Duration = Duration::from_millis(60);

/// Visual phase of a card currently being spring-loaded by a held `PaneDrag`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpringVisual {
    /// Quiet borderless neutral hover during initial dwell.
    Hover,
    /// Subtle neutral surface peak for blink 1 or blink 2 (borderless).
    PulseOn,
    /// Brief rest between blinks to create an unmistakable double-pulse.
    PulseOff,
    /// Spring-load has already switched the main canvas to this card.
    Fired,
}

/// Exact gap/slot target resolved for a card reorder or standalone pane drop.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct InsertSlot {
    pub place: Place,
    pub placement: CardPlacement,
    /// Row index in `SidebarLayout::rows` right before which the visual gap opens.
    pub gap_row_ix: usize,
    /// Unscrolled Y where the visual gap begins (used for hysteresis locking).
    pub gap_y: f32,
}

/// Semantic target resolved while dragging over the sidebar list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DragTarget {
    /// Spatial rearrangement / opened gap between cards (zero lines, zero borders).
    Slot(InsertSlot),
    /// Hovering center body of a valid target card to spring-load / combine.
    SpringCard { card_id: String, place: Place },
}

/// What is currently being dragged over the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ActiveDragKind {
    Card {
        card_id: String,
        machine: Machine,
        vacate_row_ix: Option<usize>,
    },
    Pane {
        source: PaneDragSource,
        /// `Some(row_ix)` when the dragged pane is already a standalone 1-pane
        /// card (vacates its own row smoothly on rearrange); `None` when pulling
        /// a session out of a multi-pane card (adds a new row via slide-apart).
        vacate_row_ix: Option<usize>,
    },
}

impl ActiveDragKind {
    pub(super) fn vacate_row_ix(&self) -> Option<usize> {
        match self {
            Self::Card { vacate_row_ix, .. } | Self::Pane { vacate_row_ix, .. } => *vacate_row_ix,
        }
    }

    pub(super) fn vacated_card_id(&self) -> Option<&str> {
        match self {
            Self::Card { card_id, .. } => Some(card_id.as_str()),
            Self::Pane { source, .. } if !source.shared => Some(source.card_id.as_str()),
            Self::Pane { .. } => None,
        }
    }
}

/// Active spring-load hover state for a target card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SpringState {
    pub card_id: String,
    pub visual: SpringVisual,
}

#[derive(Clone, Copy, Debug)]
struct SlideAnim {
    from: f32,
    to: f32,
    timeline: Timeline,
}

impl SlideAnim {
    fn value(&self) -> f32 {
        let eased = disclosure_progress(self.timeline.time());
        self.from + (self.to - self.from) * eased
    }

    fn finished(&self) -> bool {
        self.timeline.finished()
    }
}

/// Smoothly animates per-row vertical Y-offsets (`px`) during fluid drag
/// rearrangement, reversing cleanly mid-flight and respecting reduced motion.
#[derive(Default)]
pub(super) struct RowSlideMotion {
    targets: HashMap<String, f32>,
    anims: HashMap<String, SlideAnim>,
}

impl RowSlideMotion {
    /// Updates every row's target vertical offset (`px`). Returns `true` while
    /// at least one row is actively gliding and needs animation frames.
    pub(super) fn sync(
        &mut self,
        next_targets: &[(String, f32)],
        animate: bool,
    ) -> bool {
        self.sync_with(next_targets, animate, Timeline::start)
    }

    fn sync_with(
        &mut self,
        next_targets: &[(String, f32)],
        animate: bool,
        mut make_timeline: impl FnMut(Duration) -> Timeline,
    ) -> bool {
        let mut seen = HashMap::with_capacity(next_targets.len());
        for (key, target) in next_targets {
            seen.insert(key.as_str(), *target);
        }

        // Rows that no longer have a non-zero target glide smoothly back to 0.
        let existing_keys: Vec<String> = self.targets.keys().cloned().collect();
        for key in existing_keys {
            if !seen.contains_key(key.as_str()) {
                let current = self.offset(&key);
                if !animate || current.abs() < 0.25 {
                    self.targets.remove(&key);
                    self.anims.remove(&key);
                } else if self.targets.get(&key).copied().unwrap_or(0.).abs() >= 0.25 {
                    self.targets.insert(key.clone(), 0.);
                    self.anims.insert(
                        key,
                        SlideAnim {
                            from: current,
                            to: 0.,
                            timeline: make_timeline(SLIDE_DURATION),
                        },
                    );
                }
            }
        }

        for (key, target) in next_targets {
            let prev_target = self.targets.get(key).copied().unwrap_or(0.);
            if (prev_target - *target).abs() >= 0.25 {
                let current = self.offset(key);
                self.targets.insert(key.clone(), *target);
                if animate && (current - *target).abs() >= 0.25 {
                    self.anims.insert(
                        key.clone(),
                        SlideAnim {
                            from: current,
                            to: *target,
                            timeline: make_timeline(SLIDE_DURATION),
                        },
                    );
                } else {
                    self.anims.remove(key);
                }
            } else if !animate {
                self.anims.remove(key);
            }
        }

        self.anims.retain(|key, anim| {
            if anim.finished() {
                if anim.to.abs() < 0.25 {
                    self.targets.remove(key);
                }
                false
            } else {
                true
            }
        });
        !self.anims.is_empty()
    }

    /// Current animated vertical offset (`px`) for row `key`.
    pub(super) fn offset(&self, key: &str) -> f32 {
        if let Some(anim) = self.anims.get(key) {
            anim.value()
        } else {
            self.targets.get(key).copied().unwrap_or(0.)
        }
    }

    /// Immediately clears all offsets without animation (used after a committed
    /// drop when the updated layout already reflects the slid positions).
    pub(super) fn reset_immediate(&mut self) {
        self.targets.clear();
        self.anims.clear();
    }
}

/// Complete live drag state owned by [`super::AgentSidebar`].
#[derive(Default)]
pub(super) struct SidebarDragState {
    pub active: Option<ActiveDragKind>,
    pub target: Option<DragTarget>,
    pub spring: Option<SpringState>,
    pub slides: RowSlideMotion,
}

impl SidebarDragState {
    /// Computes the exact visual row slide targets for `layout` given the
    /// current `active` drag and `target`.
    pub(super) fn compute_row_targets(&self, layout: &SidebarLayout) -> Vec<(String, f32)> {
        let Some(active) = &self.active else {
            return Vec::new();
        };
        let stride = layout.row_stride;
        if stride <= 0. {
            return Vec::new();
        }
        let vacate = active.vacate_row_ix();
        let gap = match &self.target {
            Some(DragTarget::Slot(slot)) => Some(slot.gap_row_ix),
            // Spring-loading or idle hover: cards rest calmly in their natural slots.
            Some(DragTarget::SpringCard { .. }) | None => {
                // When dragging a Card within the sidebar and currently outside
                // any valid drop target, still close no gap (card rests at its slot).
                return Vec::new();
            }
        };
        let Some(gap_ix) = gap else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (ix, row) in layout.rows.iter().enumerate() {
            if vacate == Some(ix) {
                continue;
            }
            let mut delta = 0.;
            if let Some(v) = vacate
                && ix > v
            {
                delta -= stride;
            }
            if ix >= gap_ix {
                delta += stride;
            }
            if delta.abs() >= 0.25 {
                out.push((row.key.clone(), delta));
            }
        }
        out
    }

    /// Whether `card_id`'s row should be rendered invisible because it is
    /// currently lifted under the user's cursor (rearranging smoothly).
    pub(super) fn hides_card(&self, card_id: &str) -> bool {
        if !matches!(self.target, Some(DragTarget::Slot(_))) {
            return false;
        }
        self.active
            .as_ref()
            .and_then(ActiveDragKind::vacated_card_id)
            == Some(card_id)
    }

    pub(super) fn spring_visual_for(&self, card_id: &str) -> Option<SpringVisual> {
        self.spring
            .as_ref()
            .filter(|s| s.card_id == card_id)
            .map(|s| s.visual)
    }

    /// Currently open non-vacated gap `(gap_y, stride)` for hysteresis hit-testing
    /// when pulling a session out of a multi-pane card.
    pub(super) fn open_additive_gap(&self, stride: f32) -> Option<(f32, f32)> {
        if self.active.as_ref().and_then(ActiveDragKind::vacate_row_ix).is_some() {
            return None;
        }
        match &self.target {
            Some(DragTarget::Slot(slot)) => Some((slot.gap_y, stride)),
            _ => None,
        }
    }
}

/// Finds the flat row index of card `card_id` in `layout`.
pub(super) fn card_row_index(layout: &SidebarLayout, card_id: &str) -> Option<usize> {
    layout.rows.iter().position(|row| {
        matches!(&row.kind, SidebarRowKind::Card { card_id: id, .. } if id == card_id)
    })
}

/// Finds the flat row index of the first child row belonging to `place`
/// (immediately after its heading, or its `EmptySpace` / `EmptyMachine` row).
fn first_row_of_place(layout: &SidebarLayout, place: &Place) -> Option<usize> {
    for (ix, row) in layout.rows.iter().enumerate() {
        match &row.kind {
            SidebarRowKind::Card { place: p, .. } if p == place => return Some(ix),
            SidebarRowKind::EmptySpace { place: p, .. } if p == place => return Some(ix),
            SidebarRowKind::EmptyMachine { machine, .. }
                if place.space.is_none() && machine == &place.machine =>
            {
                return Some(ix);
            }
            _ => {}
        }
    }
    // Folded Space heading: insert visually right after the heading row.
    layout.rows.iter().position(|row| match &row.kind {
        SidebarRowKind::SpaceHeading {
            space_id, machine, ..
        } => place.space.as_deref() == Some(space_id.as_str()) && machine == &place.machine,
        SidebarRowKind::ChatsHeading { machine, .. } => {
            place.space.is_none() && machine == &place.machine
        }
        _ => false,
    })
    .map(|ix| ix + 1)
}

/// Resolves the live spatial rearrangement slot for a sidebar [`CardDrag`] at
/// unscrolled vertical coordinate `list_y`.
pub(super) fn resolve_card_drag(
    layout: &SidebarLayout,
    dragged_card_id: &str,
    dragged_machine: &Machine,
    list_y: f32,
) -> Option<DragTarget> {
    let vacate_ix = card_row_index(layout, dragged_card_id);

    for (ix, row) in layout.rows.iter().enumerate() {
        if list_y < row.top || list_y >= row.top + row.height {
            continue;
        }
        match &row.kind {
            SidebarRowKind::Card { card_id, place, .. } => {
                if &place.machine != dragged_machine {
                    return None;
                }
                if card_id == dragged_card_id {
                    // Hovering back over own vacated slot: keep every sibling at 0.
                    return Some(DragTarget::Slot(InsertSlot {
                        place: place.clone(),
                        placement: CardPlacement::Before(card_id.clone()),
                        gap_row_ix: ix + 1,
                        gap_y: row.top,
                    }));
                }
                // Same-place constant-height slot swap (exact Apple Home Screen feel):
                // hovering any slot `ix > vacate_ix` puts card AFTER `card_id` (opening slot `ix`),
                // hovering any slot `ix < vacate_ix` puts card BEFORE `card_id` (opening slot `ix`).
                let same_place_below = vacate_ix.is_some_and(|v| {
                    v < ix
                        && matches!(
                            &layout.rows[v].kind,
                            SidebarRowKind::Card { place: vp, .. } if vp == place
                        )
                });
                let same_place_above = vacate_ix.is_some_and(|v| {
                    v > ix
                        && matches!(
                            &layout.rows[v].kind,
                            SidebarRowKind::Card { place: vp, .. } if vp == place
                        )
                });
                if same_place_below {
                    return Some(DragTarget::Slot(InsertSlot {
                        place: place.clone(),
                        placement: CardPlacement::After(card_id.clone()),
                        gap_row_ix: ix + 1,
                        gap_y: row.top,
                    }));
                }
                if same_place_above {
                    return Some(DragTarget::Slot(InsertSlot {
                        place: place.clone(),
                        placement: CardPlacement::Before(card_id.clone()),
                        gap_row_ix: ix,
                        gap_y: row.top,
                    }));
                }
                // Cross-place (e.g., loose <-> Space): split by row midpoint.
                let rel_y = ((list_y - row.top) / row.height.max(1.)).clamp(0., 1.);
                if rel_y < 0.5 {
                    return Some(DragTarget::Slot(InsertSlot {
                        place: place.clone(),
                        placement: CardPlacement::Before(card_id.clone()),
                        gap_row_ix: ix,
                        gap_y: row.top,
                    }));
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: place.clone(),
                    placement: CardPlacement::After(card_id.clone()),
                    gap_row_ix: ix + 1,
                    gap_y: row.top + row.height,
                }));
            }
            SidebarRowKind::SpaceHeading {
                space_id, machine, ..
            } => {
                if machine != dragged_machine {
                    return None;
                }
                let place = Place {
                    machine: machine.clone(),
                    space: Some(space_id.clone()),
                };
                let gap_row_ix = first_row_of_place(layout, &place).unwrap_or(ix + 1);
                let gap_y = layout
                    .rows
                    .get(gap_row_ix)
                    .map_or(row.top + row.height, |r| r.top);
                return Some(DragTarget::Slot(InsertSlot {
                    place,
                    placement: CardPlacement::First,
                    gap_row_ix,
                    gap_y,
                }));
            }
            SidebarRowKind::ChatsHeading { machine, .. } => {
                if machine != dragged_machine {
                    return None;
                }
                let place = Place::loose(machine.clone());
                let gap_row_ix = first_row_of_place(layout, &place).unwrap_or(ix + 1);
                let gap_y = layout
                    .rows
                    .get(gap_row_ix)
                    .map_or(row.top + row.height, |r| r.top);
                return Some(DragTarget::Slot(InsertSlot {
                    place,
                    placement: CardPlacement::First,
                    gap_row_ix,
                    gap_y,
                }));
            }
            SidebarRowKind::EmptySpace { place, .. } => {
                if &place.machine != dragged_machine {
                    return None;
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: place.clone(),
                    placement: CardPlacement::First,
                    gap_row_ix: ix,
                    gap_y: row.top,
                }));
            }
            SidebarRowKind::EmptyMachine { machine, .. } => {
                if machine != dragged_machine {
                    return None;
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: Place::loose(machine.clone()),
                    placement: CardPlacement::First,
                    gap_row_ix: ix,
                    gap_y: row.top,
                }));
            }
            _ => return None,
        }
    }
    None
}

/// Resolves the live drag target for a chat header [`PaneDrag`] at unscrolled
/// vertical coordinate `list_y`, with jitter-free hysteresis when an additive
/// gap is open for pulling a session out of a multi-pane card.
pub(super) fn resolve_pane_drag(
    layout: &SidebarLayout,
    source: &PaneDragSource,
    prev_target: Option<&DragTarget>,
    open_additive_gap: Option<(f32, f32)>,
    can_combine: impl Fn(&str) -> bool,
    list_y: f32,
) -> Option<DragTarget> {
    let stride = layout.row_stride.max(1.);
    let edge_px = stride * PANE_EDGE_FRACTION;

    // Hysteresis lock while an additive gap is open (pulling a session out of a
    // multi-pane card): pointer comfortably inside the opened slot (plus edge
    // margins) stays locked on that slot without oscillating.
    let effective_y = if let Some((gap_y, gap_h)) = open_additive_gap {
        if list_y >= gap_y - edge_px && list_y <= gap_y + gap_h + edge_px
            && let Some(DragTarget::Slot(slot)) = prev_target {
                return Some(DragTarget::Slot(slot.clone()));
            }
        if list_y > gap_y + gap_h + edge_px {
            list_y - gap_h
        } else {
            list_y
        }
    } else {
        list_y
    };

    let vacate_ix = (!source.shared)
        .then(|| card_row_index(layout, &source.card_id))
        .flatten();

    for (ix, row) in layout.rows.iter().enumerate() {
        if effective_y < row.top || effective_y >= row.top + row.height {
            continue;
        }
        match &row.kind {
            SidebarRowKind::Card { card_id, place, .. } => {
                if place.machine != source.machine {
                    return None;
                }
                let rel_y = ((effective_y - row.top) / row.height.max(1.)).clamp(0., 1.);
                let same_card = card_id == &source.card_id;
                if same_card {
                    if !source.shared {
                        return None;
                    }
                    if rel_y < PANE_EDGE_FRACTION {
                        return Some(DragTarget::Slot(InsertSlot {
                            place: place.clone(),
                            placement: CardPlacement::Before(card_id.clone()),
                            gap_row_ix: ix,
                            gap_y: row.top,
                        }));
                    }
                    if rel_y > 1. - PANE_EDGE_FRACTION {
                        return Some(DragTarget::Slot(InsertSlot {
                            place: place.clone(),
                            placement: CardPlacement::After(card_id.clone()),
                            gap_row_ix: ix + 1,
                            gap_y: row.top + row.height,
                        }));
                    }
                    return None;
                }

                let combine_ok = can_combine(card_id);
                let in_center = (PANE_EDGE_FRACTION..=1. - PANE_EDGE_FRACTION).contains(&rel_y);
                if in_center && combine_ok {
                    return Some(DragTarget::SpringCard {
                        card_id: card_id.clone(),
                        place: place.clone(),
                    });
                }

                let insert_before = rel_y < 0.5;
                if insert_before {
                    // For standalone pane reordering: avoid shifting when already
                    // immediately before `card_id` in the same place.
                    if vacate_ix.is_some_and(|v| v + 1 == ix)
                        && matches!(
                            &layout.rows[ix - 1].kind,
                            SidebarRowKind::Card { place: vp, .. } if vp == place
                        )
                    {
                        return None;
                    }
                    return Some(DragTarget::Slot(InsertSlot {
                        place: place.clone(),
                        placement: CardPlacement::Before(card_id.clone()),
                        gap_row_ix: ix,
                        gap_y: row.top,
                    }));
                }
                if vacate_ix.is_some_and(|v| ix + 1 == v)
                    && matches!(
                        &layout.rows[ix + 1].kind,
                        SidebarRowKind::Card { place: vp, .. } if vp == place
                    )
                {
                    return None;
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: place.clone(),
                    placement: CardPlacement::After(card_id.clone()),
                    gap_row_ix: ix + 1,
                    gap_y: row.top + row.height,
                }));
            }
            SidebarRowKind::SpaceHeading {
                space_id, machine, ..
            } => {
                if machine != &source.machine {
                    return None;
                }
                let place = Place {
                    machine: machine.clone(),
                    space: Some(space_id.clone()),
                };
                let gap_row_ix = first_row_of_place(layout, &place).unwrap_or(ix + 1);
                let gap_y = layout
                    .rows
                    .get(gap_row_ix)
                    .map_or(row.top + row.height, |r| r.top);
                return Some(DragTarget::Slot(InsertSlot {
                    place,
                    placement: CardPlacement::First,
                    gap_row_ix,
                    gap_y,
                }));
            }
            SidebarRowKind::ChatsHeading { machine, .. } => {
                if machine != &source.machine {
                    return None;
                }
                let place = Place::loose(machine.clone());
                let gap_row_ix = first_row_of_place(layout, &place).unwrap_or(ix + 1);
                let gap_y = layout
                    .rows
                    .get(gap_row_ix)
                    .map_or(row.top + row.height, |r| r.top);
                return Some(DragTarget::Slot(InsertSlot {
                    place,
                    placement: CardPlacement::First,
                    gap_row_ix,
                    gap_y,
                }));
            }
            SidebarRowKind::EmptySpace { place, .. } => {
                if place.machine != source.machine {
                    return None;
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: place.clone(),
                    placement: CardPlacement::First,
                    gap_row_ix: ix,
                    gap_y: row.top,
                }));
            }
            SidebarRowKind::EmptyMachine { machine, .. } => {
                if machine != &source.machine {
                    return None;
                }
                return Some(DragTarget::Slot(InsertSlot {
                    place: Place::loose(machine.clone()),
                    placement: CardPlacement::First,
                    gap_row_ix: ix,
                    gap_y: row.top,
                }));
            }
            _ => return None,
        }
    }

    // Empty area below all rows: detach/move to the bottom of the source machine.
    if effective_y >= 0. {
        let place = Place::loose(source.machine.clone());
        let last_card_ix = layout.rows.iter().rposition(|row| {
            matches!(&row.kind, SidebarRowKind::Card { place: p, .. } if p == &place)
        });
        let gap_row_ix = last_card_ix.map_or(layout.rows.len(), |i| i + 1);
        let gap_y = layout
            .rows
            .get(gap_row_ix)
            .map_or(layout.total_height, |r| r.top);
        return Some(DragTarget::Slot(InsertSlot {
            place,
            placement: CardPlacement::Last,
            gap_row_ix,
            gap_y,
        }));
    }
    None
}

/// Helper matching `Sessions::library` combine eligibility.
pub(super) fn card_can_combine(card: &crate::app::sessions::Card) -> bool {
    !card.is_draft() && card.sessions.len() < CARD_SESSIONS
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_sidebar/drag.rs"]
mod unit_tests;
