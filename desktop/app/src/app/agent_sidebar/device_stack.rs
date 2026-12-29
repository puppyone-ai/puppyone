//! Window-local list measurements and disclosure for the computer sidebar.
use super::layout::{SidebarLayout, SidebarRow, SidebarRowKind, sync_list_state};
use super::*;
use crate::ui::motion::{DISCLOSURE_DURATION, FrameTimeline, disclosure_progress};

struct History {
    list: ListState,
    keys: Vec<(String, f32)>,
}

/// Only the rows actually on screen at the time of the switch can retract.
/// Never retain a view, a thread, or a second interactive list for them.
struct Closing {
    rows: Vec<SidebarRow>,
    offset: Pixels,
    height: f32,
}

impl Closing {
    fn capture(layout: &SidebarLayout, list: &ListState) -> Self {
        let top = list.logical_scroll_top();
        let mut left = list.viewport_bounds().size.height + top.offset_in_item;
        let mut rows = Vec::new();
        for row in layout.rows.iter().skip(top.item_ix) {
            if left <= px(0.) {
                break;
            }
            left -= px(row.height);
            let mut row = row.clone();
            row.closing = true;
            rows.push(row);
        }
        Self {
            rows,
            offset: top.offset_in_item,
            height: layout.total_height,
        }
    }
}

/// Share one clock between the closing and opening sections. Their fractions
/// sum to at most one, even if the user changes direction halfway through.
struct Change {
    from: HashMap<Machine, f32>,
    clock: FrameTimeline,
}

#[derive(Default)]
pub(super) struct DeviceStack {
    owner: Option<Machine>,
    histories: HashMap<Machine, History>,
    closing: HashMap<Machine, Closing>,
    target: Option<Machine>,
    change: Option<Change>,
    pub(super) browsing_generation: Option<u64>,
    pub(super) folded: bool,
    pub(super) composing: Option<Machine>,
    pub(super) reveal_draft: bool,
}

impl DeviceStack {
    pub(super) fn showing(&self, machine: &Machine) -> bool {
        !self.folded && self.target.as_ref() == Some(machine) && !self.reveal_draft
    }

    pub(super) fn openness(&self, machine: &Machine) -> f32 {
        let to = if self.target.as_ref() == Some(machine) {
            1.
        } else {
            0.
        };
        let Some(change) = &self.change else {
            return to;
        };
        let from = change.from.get(machine).copied().unwrap_or_default();
        from + (to - from) * disclosure_progress(change.clock.time())
    }

    pub(super) fn tick(&mut self, window: &mut Window, cx: &App) {
        if let Some(change) = &mut self.change {
            change.clock.tick(cx.background_executor().now());
            if cx.reduce_motion() || change.clock.finished() {
                self.change = None;
                self.closing.clear();
            } else {
                window.request_animation_frame();
            }
        }
    }

    fn switch(
        &mut self,
        target: Option<Machine>,
        previous: &SidebarLayout,
        list: &ListState,
        machines: &[model::MachineDescriptor],
        animate: bool,
    ) {
        if !animate {
            self.change = None;
            self.closing.clear();
        } else if self.target != target {
            let from: HashMap<_, _> = machines
                .iter()
                .map(|m| (m.machine.clone(), self.openness(&m.machine)))
                .filter(|(_, open)| *open > 0.)
                .collect();
            if let Some(old) = &self.target
                && from.contains_key(old)
            {
                self.closing
                    .insert(old.clone(), Closing::capture(previous, list));
            }
            self.closing
                .retain(|key, _| from.contains_key(key) && Some(key) != target.as_ref());
            let distance = target.as_ref().map_or_else(
                || from.values().sum::<f32>(),
                |key| 1. - from.get(key).copied().unwrap_or_default(),
            );
            self.change = Some(Change {
                from,
                clock: FrameTimeline::new(DISCLOSURE_DURATION.mul_f32(distance.clamp(0.05, 1.))),
            });
        }
        self.target = target;
    }

    /// Search has its own temporary list. Keep the measured heights and
    /// exact fractional scroll position of each computer while it is away.
    pub(super) fn reconcile(
        &mut self,
        list: &mut ListState,
        prev: &mut SidebarLayout,
        next: &SidebarLayout,
        owner: Option<Machine>,
        animate: bool,
    ) {
        let machines = &next.rail_machines;
        let live = |key: &Machine| machines.iter().any(|m| &m.machine == key);
        self.histories.retain(|key, _| live(key));
        let switching = self.owner != owner;
        if let Some(machine) = &owner {
            if !next
                .rows
                .iter()
                .any(|r| matches!(r.kind, SidebarRowKind::DeviceDraft))
            {
                self.composing = None;
            }
            if self.composing.as_ref() != Some(machine) {
                self.reveal_draft = false;
            }
        }
        if switching {
            self.folded = false;
        }
        let continuous = self.owner.as_ref().is_some_and(live)
            && owner.is_some()
            && machines
                .iter()
                .map(|m| &m.machine)
                .eq(prev.rail_machines.iter().map(|m| &m.machine));
        self.switch(
            owner.clone().filter(|_| !self.folded),
            prev,
            list,
            machines,
            animate && continuous,
        );

        let mut keys = std::mem::take(&mut prev.row_keys);
        if switching {
            let restore = owner.as_ref().and_then(|key| self.histories.remove(key));
            let outgoing = History {
                list: list.clone(),
                keys,
            };
            if let Some(old) = self.owner.take().filter(live) {
                self.histories.insert(old, outgoing);
            }
            self.owner = owner;
            if let Some(history) = restore {
                *list = history.list;
                keys = history.keys;
            } else {
                if self.owner.is_some() {
                    self.reveal_draft = false;
                }
                *list = ListState::new(next.rows.len(), ListAlignment::Top, px(200.))
                    .with_uniform_item_height(px(next.row_stride));
                return;
            }
        }
        if self.owner.is_some() && std::mem::take(&mut self.reveal_draft) {
            list.scroll_to(ListOffset::default());
        }
        if keys == next.row_keys {
            return;
        }
        let top = list.logical_scroll_top();
        let at_start = top.item_ix == 0 && top.offset_in_item == px(0.);
        // Seed large batches on initial history arrival. A draft, submission
        // or deletion only splices the affected range, preserving other rows.
        if next.rows.len() > keys.len() + 1 || prev.row_stride != next.row_stride {
            list.reset_with_uniform_height(next.rows.len(), px(next.row_stride));
        } else {
            sync_list_state(list, &keys, &next.row_keys);
        }
        if at_start {
            list.scroll_to(ListOffset::default());
        } else if let Some((id, _)) = keys.get(top.item_ix)
            && let Some(item_ix) = next.row_keys.iter().position(|(key, _)| key == id)
        {
            list.scroll_to(ListOffset { item_ix, ..top });
        }
    }
}

impl AgentSidebar {
    #[cfg(test)]
    pub(in crate::app) fn advance_device_disclosure(
        &mut self,
        by: std::time::Duration,
        cx: &mut Context<Self>,
    ) {
        if let Some(change) = &mut self.devices.change {
            change.clock.advance(by);
            cx.notify();
        }
    }

    pub(super) fn device_body(
        &self,
        m: &model::MachineDescriptor,
        live: Option<AnyElement>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let share = self.devices.openness(&m.machine);
        let body = v_flex()
            .min_h_0()
            .flex_basis(px(0.))
            .flex_grow(share)
            .overflow_hidden();
        if let Some(list) = live {
            // A new or resized GPUI list forgets its size hints when it
            // measures its width. Refill them after the list's own prepaint,
            // without resetting the scroll offset or measuring offscreen rows.
            let state = self.list_state.clone();
            let previous = state.viewport_bounds().size.width;
            let stride = px(self.layout.row_stride);
            let hints = canvas(
                move |_, _, _| {
                    if previous != state.viewport_bounds().size.width {
                        state.with_uniform_item_height(stride);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0();
            return Some(
                body.relative()
                    .max_h(px(self.layout.total_height * share))
                    .child(list)
                    .child(hints),
            );
        }
        let old = self.devices.closing.get(&m.machine)?;
        let s = self.sessions.read(cx);
        let id = format!("agent-sidebar-closing-{}", m.key);
        let rows = old.rows.iter().map(|row| {
            let mut slot = div().w_full().flex_none().h(px(row.height));
            if let SidebarRowKind::Card { card_id, .. } = &row.kind
                && !s
                    .library()
                    .card(card_id)
                    .is_some_and(|c| c.machine == m.machine && s.listed(c))
            {
                return slot;
            }
            slot = slot.child(self.render_row_kind(s, row, t, cx));
            slot
        });
        Some(
            body.debug_selector(move || id.clone())
                .max_h(px(old.height * share))
                .child(
                    v_flex()
                        .flex_none()
                        .w_full()
                        .relative()
                        .top(-old.offset)
                        .children(rows),
                ),
        )
    }
}
