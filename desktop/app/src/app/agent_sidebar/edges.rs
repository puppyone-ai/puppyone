//! The list scrolls just under the fixed controls. Its first and last rows
//! still come to rest in the unobscured part of the sidebar.
use super::*;
use crate::ui::scroll_edge::{self, Edge};

// Feather into the fixed rows' inner padding, keeping scrolled titles
// clear of the machine name and account text.
pub(super) const TOP: f32 = 8.;
pub(super) const BOTTOM: f32 = 10.;
const FEATHER: f32 = 12.;

impl AgentSidebar {
    pub(super) fn scroll_surface(&self, rows: List, t: &Theme) -> AnyElement {
        if self.has_custom_surface() || self.card_skin.regions.sidebar.is_some() {
            return rows.size_full().into_any_element();
        }
        let (top, bottom) = if self.layout.mode.under_controls {
            (TOP, BOTTOM)
        } else {
            (0., 0.)
        };
        let state = self.list_state.clone();
        let ground = t.sidebar;
        // Read the measured range at paint time, after this frame's list
        // layout. There is no scroll listener or extra invalidation.
        let fades = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let y = -f32::from(state.scroll_px_offset_for_scrollbar().y);
                let max = f32::from(state.max_offset_for_scrollbar().y);
                let inside =
                    FEATHER.min((f32::from(bounds.size.height) - top - bottom).max(0.) / 2.);
                for (edge, overlap, beyond) in
                    [(Edge::Top, top, y), (Edge::Bottom, bottom, max - y)]
                {
                    if beyond > 0. {
                        scroll_edge::paint(
                            window,
                            bounds,
                            edge,
                            ground,
                            overlap + inside.min(beyond),
                            1.,
                        );
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        div()
            .debug_selector(|| "agent-sidebar-scroll-surface".into())
            .absolute()
            .left_0()
            .right_0()
            .top(px(-top))
            .bottom(px(-bottom))
            .child(rows.size_full())
            .child(fades)
            .when(self.layout.mode.under_controls, |d| {
                // A visible sliver of text must never take a click intended
                // for the machine, the organization, or their blank margins.
                let guard = || {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .block_mouse_except_scroll()
                };
                d.child(guard().top_0().h(px(top)))
                    .child(guard().bottom_0().h(px(bottom)))
            })
            .into_any_element()
    }
}
