//! One row above whatever the right side shows of a computer, while it looks at
//! computers of its own: which one, Screen or Files, and the way out.
use super::{ContextDrawer, inspector_header_height};
use crate::{
    app::chrome::window_frame::title_bar,
    features::settings::ComputersPanel,
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{Icon, IconButton, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};
use po_ui_templates::surface::{Node, Region, Slot};

#[derive(Default)]
pub(in crate::app) struct PanelHeader {
    pub back: Option<AnyElement>,
    pub mark: Option<AnyElement>,
    pub title: String,
    pub note: Option<String>,
    pub tabs: Vec<AnyElement>,
    pub end: Vec<AnyElement>,
}

impl PanelHeader {
    pub(in crate::app) fn overview_title(has_phone: bool) -> String {
        crate::localization::t(if has_phone {
            "ade.overview.devices"
        } else {
            "ade.overview.title"
        })
        .to_owned()
    }
}

impl ContextDrawer {
    pub(in crate::app::right_sidebar) fn set_panel(
        &mut self,
        panel: Option<ComputersPanel>,
        cx: &mut Context<Self>,
    ) {
        if self.panel != panel {
            self.panel = panel;
            self.reconcile_phone(cx);
            cx.notify();
        }
    }

    pub(in crate::app::right_sidebar) fn phone_view(&self) -> Option<AnyElement> {
        self.devices.body()
    }

    pub(in crate::app::right_sidebar) fn panel_header(
        &self,
        header: PanelHeader,
        cx: &App,
    ) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().left;
        let space = visuals::spacing();
        let skin = &self.files_browser.read(cx).skin;
        let root = skin.root(Region::Drawer);
        let spacer = if self.preferences.read(cx).state.experimental.hidden_header {
            title_bar::drag_area("header-drag-inspector")
                .flex_1()
                .min_w_0()
                .into_any_element()
        } else {
            div().flex_1().min_w_0().into_any_element()
        };
        let tabs = !header.tabs.is_empty();
        let bar = h_flex()
            .id("inspector-drawer-header")
            .debug_selector(|| "inspector-drawer-header".into())
            .relative()
            .w_full()
            .h(px(inspector_header_height()))
            .flex_shrink_0()
            .items_center()
            .border_color(t.divider);
        let node = root.find(Slot::DrawerHeader);
        let bar = match node {
            Some(n) => n.paint.apply(bar, false).gap(px(n.gap_px().into())),
            None => bar.px(px(space.normal)),
        };
        header_divider(bar, node, skin.resolve_drawer().divider, &t)
            .children(header.back)
            .child(
                h_flex()
                    .min_w_0()
                    .flex_shrink(1.)
                    .gap(px(space.inline))
                    .pl(px(space.tight))
                    .items_center()
                    .children(header.mark)
                    .child(
                        div()
                            .debug_selector(|| "computers-panel-title".into())
                            .min_w_0()
                            .truncate()
                            .text_size(px(ty.content))
                            .line_height(px(ty.line_height))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(header.title),
                    )
                    .children(header.note.map(|note| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ty.meta))
                            .line_height(px(ty.line_height))
                            .text_color(t.muted)
                            .child(note)
                    })),
            )
            .when(tabs, |bar| {
                bar.child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .child(
                            div()
                                .w(px(space.stroke))
                                .h(px(ty.content))
                                .mx(px(space.tight))
                                .bg(t.sidebar_divider),
                        )
                        .children(header.tabs),
                )
            })
            .child(spacer)
            .children(header.end)
            .into_any_element()
    }
}

/// The rule under the first row, painted the way the drawer template asks for.
pub(super) fn header_divider<T: ParentElement + Styled>(
    bar: T,
    node: Option<&Node>,
    divider: po_theme::visuals::DrawerDivider,
    t: &theme::Theme,
) -> T {
    use po_theme::visuals::DrawerDivider;
    if node.is_some_and(|n| n.paint.has_border_bottom()) {
        return bar;
    }
    match divider {
        DrawerDivider::None => bar,
        DrawerDivider::Full => bar.border_b_1(),
        DrawerDivider::Inset(inset) => bar.child(
            div()
                .debug_selector(|| "inspector-drawer-header-divider".into())
                .absolute()
                .bottom_0()
                .left(px(inset))
                .right(px(inset))
                .h(px(visuals::spacing().stroke))
                .bg(t.sidebar_divider),
        ),
    }
}

/// `boxed` tabs fill when selected; the others only change their ink.
pub(super) fn resource_tab(
    id: &'static str,
    selected: bool,
    boxed: bool,
    label: String,
    t: &theme::Theme,
) -> Stateful<Div> {
    let ty = theme::ty().left;
    let colors = t.drawer_colors();
    let (text, pressed) = (t.text, colors.selected_hover);
    let hover = if selected { pressed } else { colors.hover };
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(theme::control_compact()))
        .px(px(visuals::spacing().normal))
        .items_center()
        .rounded(px(visuals::corners().button))
        .when(selected && boxed, |tab| tab.bg(colors.selected))
        .min_w_0()
        .text_size(px(ty.content))
        .line_height(px(ty.line_height))
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if selected { t.text } else { t.muted })
        .cursor(theme::navigation_cursor())
        .hover(move |s| {
            let s = if boxed { s.bg(hover) } else { s };
            s.text_color(text)
        })
        .active(move |s| s.bg(pressed).text_color(text))
        .child(
            div()
                .when(selected, |label| {
                    label.debug_selector(|| "inspector-selected-resource".into())
                })
                .max_w(px(visuals::drawer().widths.tab))
                .truncate()
                .child(label),
        )
}

/// A tab of the panel header.
pub(in crate::app) fn panel_tab(
    id: &'static str,
    selected: bool,
    label: String,
    cx: &App,
) -> Stateful<Div> {
    resource_tab(id, selected, false, label, &cx.palette())
}

/// An icon at the end of the panel header.
pub(in crate::app) fn panel_button(
    id: &'static str,
    icon: &'static str,
    label: String,
    cx: &App,
) -> IconButton {
    let dims = visuals::drawer();
    IconButton::new(
        id,
        Icon::new(icon)
            .with_size(px(dims.controls.icon))
            .stroke(dims.lines.icon),
    )
    .debug_selector(move || id.into())
    .small()
    .color(cx.palette().muted)
    .label(label)
}

/// Closes the right side.
pub(in crate::app) fn collapse_button(
    label: &'static str,
    t: &theme::Theme,
) -> gpui_kit::base::Button {
    let hover = t.drawer_colors().hover;
    gpui_kit::base::Button::new("inspector-computer-identity")
        .debug_selector(|| "inspector-computer-identity".into())
        .accessibility_label(label)
        .tooltip(tooltip(label))
        .size(px(theme::control_compact()))
        .flex_none()
        .rounded(px(visuals::corners().button))
        .flex()
        .items_center()
        .justify_center()
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(hover))
        .child(
            div()
                .debug_selector(|| "inspector-computer-collapse-icon".into())
                .child(
                    Icon::new("sidebar-drawer-collapse")
                        .with_size(px(visuals::drawer().controls.icon))
                        .color(t.muted),
                ),
        )
}
