//! Dedicated ADE View (`WorkspaceView::Agent`) window chrome.
//!
//! Strict top-level shell boundary:
//! `AdeChrome` renders ONLY ADE-native window controls:
//! - Leading left-sidebar expand/collapse button (`toggle_sidebar_button`)
//! - Pure traffic-light drag clearance & window drag strip
//! - App update notice and top-right active `ComputerMark` drawer trigger
//! - Optional non-macOS client-side app menu / window caption controls
//!
//! It intentionally holds ZERO access to IDE View's single-project chrome
//! (`project_context`, `Popover::Place`, `Popover::Project`, `ProjectSwitcherRail`,
//! `titlebar_livery`, `ProjectActions`, or `HeaderCoachmarks`) so IDE chrome
//! can never leak into ADE View.
mod update;

use super::{
    WindowChrome,
    window_frame::{app_menu, title_bar, window_controls},
};
use crate::{
    app::{Command, header, right_sidebar::ActiveComputerBadge, views::TopChromeState},
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{ComputerMark, Icon, IconButton, ProductIcon, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};

/// Zero-cost view facade exposing strictly ADE-safe chrome operations.
#[derive(Clone, Copy)]
pub(in crate::app) struct AdeChrome<'a> {
    chrome: &'a WindowChrome,
}

impl<'a> AdeChrome<'a> {
    pub(super) fn new(chrome: &'a WindowChrome) -> Self {
        Self { chrome }
    }

    /// ADE View non-headerless Header (`hidden_header == false`):
    /// the same window actions as the pane bar, without IDE project chrome.
    pub(super) fn header(self, cx: &mut Context<WindowChrome>) -> header::TitleBar {
        let panes = self.chrome.owners.panes.read(cx);
        let left_open = panes.explorer().open;
        let right_closed = panes.right_phase().is_settled_closed();
        let mut bar = header::TitleBar::new().leading(self.toggle_sidebar_button(left_open));
        if let Some(notice) = update::notice(false, cx) {
            bar = bar.action(notice);
        }
        if right_closed {
            bar = bar.action(self.toggle_right_sidebar_button(cx));
        }
        bar
    }

    /// Leading button that toggles ADE View's left `AgentSidebar`.
    pub(super) fn toggle_sidebar_button(self, open: bool) -> AnyElement {
        use crate::localization::t as tr;
        let label = tr(if open {
            "puppytwo.sidebar.collapse"
        } else {
            "puppytwo.sidebar.expand"
        });
        let shortcut =
            crate::platform::conventions::Conventions::current().format_primary_shortcut("\\");
        IconButton::new("expand-explorer", "panel-left")
            .debug_selector(|| "expand-explorer".into())
            .label(label)
            .tooltip_shortcut(shortcut)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(
                self.chrome
                    .listener(|s, _, _, cx| s.command(Command::ToggleExplorer, cx)),
            )
            .into_any_element()
    }

    /// Chat owns only its own visibility. Monitor navigation lives in Home's end pane.
    fn home_chat_controls(self) -> AnyElement {
        use crate::localization::t as tr;
        h_flex()
            .debug_selector(|| "ade-home-chat-controls".into())
            .h_full()
            .flex_shrink_0()
            .items_center()
            .child(
                IconButton::new("ade-home-close-chat", "chevrons-left")
                    .debug_selector(|| "ade-home-close-chat".into())
                    .label(tr("ade.overview.closeChat"))
                    .w(px(theme::control_compact()))
                    .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
                    .on_click(
                        self.chrome
                            .listener(|s, _, _, cx| s.command(Command::CloseOverviewChat, cx)),
                    ),
            )
            .into_any_element()
    }

    /// Trailing computer-logo trigger shown while ADE View's right Computer
    /// drawer is settled closed; hovering morphs the logo into `«`
    /// (`sidebar-drawer-expand`) purely via GPUI `group_hover` with zero click
    /// flicker.
    pub(super) fn toggle_right_sidebar_button(self, cx: &App) -> AnyElement {
        let sidebar = self.chrome.owners.sidebar.read(cx);
        if sidebar.computers_panel().is_some() {
            return self.computers_button();
        }
        let badge = self.chrome.active_computer_badge(cx);
        let screen = self.chrome.owners.cloud.read(cx).screen.read(cx);
        let screen_working = screen.entry_available(cx)
            && screen.operator().is_some()
            && screen.state(cx) == crate::features::screen::ScreenState::Running;
        computer_toggle_button(
            &badge,
            self.chrome.right_collapse_gen,
            screen_working,
            self.chrome
                .listener(|s, _, _, cx| s.command(Command::ToggleRightSidebar, cx)),
            cx,
        )
    }

    /// The right side holds every computer, so its button is not one of them.
    fn computers_button(self) -> AnyElement {
        IconButton::new(
            "toggle-right-sidebar",
            Icon::product(ProductIcon::Computers)
                .with_size(px(theme::visuals::sidebar().rail_icon)),
        )
        .debug_selector(|| "toggle-right-sidebar".into())
        .label(crate::localization::t("ade.overview.title"))
        .w(px(theme::control_compact()))
        .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
        .on_click(
            self.chrome
                .listener(|s, _, _, cx| s.command(Command::ToggleRightSidebar, cx)),
        )
        .into_any_element()
    }

    /// Headerless ADE left sidebar's top bar: traffic-light drag clearance
    /// (`rail == 0` invariant in ADE View) and pure window drag strip.
    pub(in crate::app) fn sidebar_bar(self, width: f32) -> AnyElement {
        h_flex()
            .h(px(theme::visuals::components().pane_header.height))
            .w(px(width))
            .flex_shrink_0()
            .overflow_hidden()
            .items_center()
            .child(
                title_bar::drag_area("header-drag-sidebar-leading")
                    .w(px(title_bar::leading_inset(0.)))
                    .flex_shrink_0(),
            )
            .child(
                title_bar::drag_area("header-drag-sidebar")
                    .flex_1()
                    .min_w_0(),
            )
            .into_any_element()
    }

    /// Headerless ADE leading window controls placed at the start of Row 1 when
    /// the left `AgentSidebar` is collapsed: traffic-light clearance, optional
    /// non-macOS app menu, and ONLY the sidebar expand toggle (never IDE's
    /// `project_context` switcher).
    pub(in crate::app) fn main_leading(self, cx: &App) -> AnyElement {
        let menu = app_menu::render(cx);
        h_flex()
            .h_full()
            .flex_shrink_0()
            .items_center()
            .pr(px(4.))
            .gap(px(2.))
            .child(
                title_bar::drag_area("header-drag-leading")
                    .w(px(title_bar::leading_inset(0.)))
                    .flex_shrink_0(),
            )
            .children(menu)
            .child(self.toggle_sidebar_button(false))
            .into_any_element()
    }

    /// The top-right group owns these actions. Its own measured width, not
    /// the window width, determines whether there is room for the label.
    pub(in crate::app) fn main_trailing(
        self,
        top: TopChromeState,
        width: f32,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let trailing_controls = top
            .captions
            .then(|| window_controls::render(window, cx))
            .flatten();
        let show_right_toggle = !top.home_chat && top.right_phase.is_settled_closed();
        let compact = width
            < if trailing_controls.is_some() {
                560.
            } else {
                420.
            };
        let notice = update::notice(compact, cx);
        if !top.home_chat && !show_right_toggle && trailing_controls.is_none() && notice.is_none() {
            return None;
        }
        let pad_right = if trailing_controls.is_some() {
            metric::TITLEBAR_CAPTION_ACTIONS_GAP
        } else {
            metric::TITLEBAR_CONTENT_END
        };
        Some(
            h_flex()
                .debug_selector(|| "ade-trailing-chrome".into())
                .h_full()
                .flex_shrink_0()
                .items_center()
                .when(
                    top.home_chat || show_right_toggle || notice.is_some(),
                    |d| {
                        d.child(
                            h_flex()
                                .h_full()
                                .items_center()
                                .gap(px(6.))
                                .pr(px(pad_right))
                                .children(notice)
                                .when(top.home_chat, |d| d.child(self.home_chat_controls()))
                                .when(show_right_toggle, |d| {
                                    d.child(self.toggle_right_sidebar_button(cx))
                                }),
                        )
                    },
                )
                .children(trailing_controls)
                .into_any_element(),
        )
    }

    /// Headerless ADE fallback top bar when `AgentBench` does not own Row 1.
    pub(in crate::app) fn main_bar(
        self,
        leading: bool,
        captions: bool,
        home_chat: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let top = TopChromeState {
            window_top: true,
            leading,
            captions,
            right_phase: self.chrome.owners.panes.read(cx).right_phase().kind(),
            home_chat,
        };
        h_flex()
            .relative()
            .h(px(theme::visuals::components().pane_header.height))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .when(leading, |d| d.child(self.main_leading(cx)))
            .child(
                title_bar::drag_area("header-drag")
                    .flex_1()
                    .min_w(px(metric::TITLEBAR_DRAG_MIN_WIDTH)),
            )
            .children(self.main_trailing(top, window.viewport_size().width.into(), window, cx))
            .into_any_element()
    }

    /// Headerless ADE main pane wrapper: when `owns_top_bar` is true (`AgentBench`
    /// renders its own Row-1 pane bar), `content` runs straight from `y = 0`;
    /// otherwise `content` sits below [`Self::main_bar`].
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn main_pane(
        self,
        leading: bool,
        end_open: bool,
        home_chat: bool,
        content: AnyElement,
        owns_top_bar: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        if owns_top_bar {
            return div()
                .relative()
                .size_full()
                .bg(cx.palette().agent())
                .child(content)
                .into_any_element();
        }
        div()
            .relative()
            .size_full()
            .bg(cx.palette().canvas)
            .child(
                div()
                    .size_full()
                    .pt(px(theme::visuals::components().pane_header.height))
                    .child(content),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(theme::visuals::components().pane_header.height))
                    .occlude()
                    .cursor(CursorStyle::Arrow)
                    .child(self.main_bar(leading, !end_open, home_chat, window, cx)),
            )
            .into_any_element()
    }
}

/// Standard ADE View top-right computer trigger shown while the Computer drawer
/// (`Files | Screen`) is collapsed: displays the active computer's `ComputerMark`
/// logo at rest and swaps instantaneously to `«` (`sidebar-drawer-expand`) via
/// GPUI `group_hover` (zero entity re-renders, zero click flash).
pub(in crate::app) fn computer_toggle_button(
    badge: &ActiveComputerBadge,
    collapse_gen: u64,
    screen_working: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    use crate::localization::t as tr;
    use gpui_kit::component::Sizable as _;
    const GROUP: &str = "toggle-right-sidebar";
    let t = cx.palette();
    let hosted = badge.hosted;
    let label = tr(if hosted {
        "puppytwo.inspector.expandCloud"
    } else {
        "puppytwo.inspector.expand"
    });
    let hover_bg = t.hover;
    let glyph = div()
        .relative()
        .size(px(18.))
        .flex_none()
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .visible()
                .group_hover(GROUP, |s| s.invisible())
                .child(
                    div()
                        .debug_selector(|| "toggle-right-sidebar-mark".into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            ComputerMark::from_identity(&badge.identity)
                                .attached_phone(badge.has_phone)
                                .size(18.)
                                .busy(badge.busy, format!("toggle-computer-{}", badge.key)),
                        ),
                ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .invisible()
                .group_hover(GROUP, |s| s.visible())
                .child(
                    div()
                        .debug_selector(|| "toggle-right-sidebar-expand-icon".into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new("sidebar-drawer-expand")
                                .with_size(px(15.))
                                .color(t.muted),
                        ),
                ),
        );
    let button = gpui_kit::base::Button::new("toggle-right-sidebar")
        .debug_selector(|| "toggle-right-sidebar".into())
        .accessibility_label(label)
        .h(px(theme::control_compact()))
        .max_w(px(210.))
        .px(px(5.))
        .gap(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::metric::SIDEBAR_ROW_RADIUS))
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(hover_bg))
        .tooltip(tooltip(badge.location.1.clone()))
        .on_click(on_click)
        .child(glyph)
        .when(
            theme::visuals::components().pane_header.location
                == po_theme::visuals::Location::DrawerButton,
            |button| {
                button.child(
                    div()
                        .debug_selector(|| "toggle-right-sidebar-location".into())
                        .min_w_0()
                        .truncate()
                        .text_color(t.ink_secondary())
                        .text_size(px(theme::ty().left.content))
                        .child(badge.location.0.clone()),
                )
            },
        );
    let wrapper = div()
        .relative()
        .flex_shrink_0()
        .group(GROUP)
        .debug_selector(move || {
            if hosted {
                "toggle-right-sidebar-cloud".into()
            } else {
                "toggle-right-sidebar-local".into()
            }
        })
        .child(button)
        .when(screen_working, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(2.))
                    .size(px(6.))
                    .visible()
                    .group_hover(GROUP, |s| s.invisible())
                    .child(
                        div()
                            .debug_selector(|| "toggle-right-sidebar-live-dot".into())
                            .size_full()
                            .rounded_full()
                            .border_1()
                            .border_color(t.agent())
                            .bg(t.success),
                    ),
            )
        });
    if collapse_gen > 0 && !cx.reduce_motion() {
        wrapper
            .with_animation(
                ElementId::NamedInteger("toggle-right-sidebar-enter".into(), collapse_gen),
                Animation::new(std::time::Duration::from_millis(140))
                    .with_easing(|t| crate::ui::motion::cubic_bezier(0., 0., 0.58, 1., t)),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
    } else {
        wrapper.into_any_element()
    }
}
