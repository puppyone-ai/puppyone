//! One interpreter for validated layout data. Native controls retain their
//! entity identities, live state, accessibility labels and event handlers.
use super::*;
use po_ui_templates::sidebar::{Kind, Node, Rows, Source};

impl AgentSidebar {
    pub(super) fn list_mode(&self, cx: &App) -> layout::ListMode {
        let view = &self.view;
        let rail = view.layout.contains(Kind::ComputerRail);
        let prefs = &self.preferences.read(cx).state.experimental;
        let two_line = view.rows == Rows::TwoLine
            || (view.source == Source::SelectedMachine
                && if rail {
                    prefs.left_sidebar_rail_two_line
                } else {
                    prefs.left_sidebar_grid_two_line
                });
        layout::ListMode {
            source: view.source,
            rail,
            two_line,
        }
    }

    pub(super) fn render_template_node(
        &self,
        node: &Node,
        list: &mut Option<AnyElement>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let gap = px(node.gap_px as f32);
        match node.kind {
            Kind::Column | Kind::Row => {
                let container = if node.kind == Kind::Row {
                    h_flex()
                } else {
                    v_flex()
                };
                Some(
                    container
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .size_full()
                        .gap(gap)
                        .children(
                            node.children
                                .iter()
                                .filter_map(|child| self.render_template_node(child, list, t, cx)),
                        )
                        .into_any_element(),
                )
            }
            Kind::ComputerGrid => Some(self.render_computer_grid(t, gap, cx)),
            Kind::ComputerRail => Some(self.render_computer_rail(t, cx)),
            Kind::MachineHeader => self
                .view
                .machine_header
                .as_ref()
                .map(|h| self.render_rail_list_header(t, h, cx)),
            Kind::NewChatRow => Some(self.render_new_chat_row(t, cx)),
            Kind::SearchBox => self.search_open.then(|| self.render_search(t, cx)),
            Kind::ChatList => list.take(),
            Kind::AccountFooter => self.render_account_footer(t, cx),
        }
    }
}
