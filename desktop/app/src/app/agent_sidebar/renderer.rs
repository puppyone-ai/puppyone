//! One interpreter for validated layout data. Native controls retain their
//! entity identities, live state, accessibility labels and event handlers.
use super::*;
use crate::theme::visuals;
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
        if self.overview || prefs.sidebar_computers {
            return layout::ListMode {
                source: Source::MachineSections,
                rail: rail && !prefs.sidebar_computers,
                two_line: false,
                under_controls: false,
                group_heading: None,
            };
        }
        layout::ListMode {
            source: view.source,
            rail,
            two_line,
            under_controls: self
                .picker_slots
                .get()
                .is_some_and(|slots| slots.in_titlebar)
                && !self.search_open
                && !self.has_custom_surface()
                && self.card_skin.regions.sidebar.is_none(),
            group_heading: (view.source == Source::SelectedMachine && view.groups_by_path())
                .then(|| self.card_skin.resolve_path_heading()),
        }
    }

    pub(super) fn render_template_node(
        &self,
        node: &Node,
        list: &mut Option<AnyElement>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if node.decorative() {
            return Some(Self::decoration(node).flex_shrink_0().into_any_element());
        }
        let gap = px(node.gap_px as f32);
        let element = match node.kind {
            // The wallpaper belongs to the background layer, never to the flex layout.
            Kind::Wallpaper | Kind::Text => None,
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
            // Arc renders this same picker below the account footer.
            Kind::ComputerGrid if self.dock.is_some() => None,
            Kind::ComputerGrid => Some(self.render_computer_grid(t, gap, cx)),
            Kind::ComputerRail => Some(self.render_computer_rail(t, cx)),
            Kind::MachineHeader => self
                .view
                .machine_header
                .as_ref()
                .map(|h| {
                    let heading = self.render_rail_list_header(t, h, cx);
                    if self.layout.mode.under_controls {
                        // Keep the header above the list in paint and hit-test
                        // order, without taking either out of normal layout.
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .flex_col_reverse()
                            .children(list.take())
                            .child(heading)
                            .into_any_element()
                    } else {
                        heading
                    }
                }),
            Kind::NewChatRow => Some(self.render_new_chat_row(t, cx)),
            Kind::SearchBox => self.search_open.then(|| self.render_search(t, cx)),
            Kind::ChatList => list.take(),
            Kind::AccountFooter => Some(self.render_account_footer(t, cx)),
        }?;
        // A wallpaper is always behind the native controls. The host owns
        // their contrast and geometry, including in light mode.
        if !self.framed_controls() || matches!(node.kind, Kind::Column | Kind::Row | Kind::ChatList)
        {
            return Some(element);
        }
        let paper = self.paper(t);
        let panel = div()
            .min_w_0()
            .flex_shrink_0()
            .bg(paper)
            .when(node.kind == Kind::ComputerRail, |d| d.h_full())
            .when(
                matches!(
                    node.kind,
                    Kind::MachineHeader | Kind::NewChatRow | Kind::SearchBox
                ),
                |d| {
                    d.mx(px(visuals::spacing().content))
                        .mb(px(visuals::spacing().compact))
                        .rounded(px(visuals::corners().dialog))
                        .border_1()
                        .border_color(theme::alpha(t.text, visuals::tints().frame_border))
                },
            )
            .child(element);
        Some(panel.into_any_element())
    }

    pub(super) fn has_custom_surface(&self) -> bool {
        self.view.artwork.is_some() || self.view.layout.paint.background.is_some()
    }

    /// Native controls get the host's light panels over a custom surface,
    /// unless the view sets them straight on it (`plain_controls`).
    pub(super) fn framed_controls(&self) -> bool {
        self.has_custom_surface()
            && self.view.controls == po_ui_templates::sidebar::Controls::Framed
    }

    pub(super) fn paper(&self, t: &Theme) -> Rgba {
        // Native rows retain the contrast of the current light or dark theme.
        let bg = self
            .view
            .layout
            .paint
            .background
            .map(rgba)
            .unwrap_or(t.sidebar);
        let tints = visuals::tints();
        let weight = if bg.r.max(bg.g).max(bg.b) < tints.paper_threshold {
            tints.paper_dark
        } else {
            tints.paper_light
        };
        theme::alpha(theme::mix(bg, t.sidebar, weight), tints.paper_opacity)
    }

    pub(super) fn render_wallpaper(&self) -> Option<AnyElement> {
        let art = self.view.artwork.as_ref()?;
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .debug_selector(|| "agent-sidebar-wallpaper".into())
                .child(
                    img(art.image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
        )
    }

    /// Decorations have no actions, entity IDs, layers or absolute positioning.
    /// Their composition and typography come entirely from the Rust template.
    fn decoration(node: &Node) -> Div {
        let text = node.kind == Kind::Text;
        let content = if text {
            let value = node.value.as_deref().unwrap_or_default().to_owned();
            let label = h_flex().items_center().justify_center();
            #[cfg(test)]
            let label = label.debug_selector({
                let value = value.clone();
                move || format!("template-label-{value}")
            });
            label.child(div().min_w_0().truncate().child(value))
        } else {
            let stack = if node.kind == Kind::Row {
                h_flex()
            } else {
                v_flex()
            };
            stack
                .gap(px(node.gap_px as f32))
                .children(node.children.iter().map(Self::decoration))
        };
        node.paint.apply(content.min_w_0().overflow_hidden(), text)
    }
}
