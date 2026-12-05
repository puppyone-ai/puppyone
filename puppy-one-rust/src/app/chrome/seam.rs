//! Without the Header (experimental): the window has no Header strip at all
//! (`layout.header.h == 0`). Every pane and its resize edge runs from the
//! window's top (`y = 0`) to its bottom, and each outer shell holds its own top
//! controls:
//!
//! - **Files outer shell (`WorkspaceView::Files`)**:
//!   - Explorer column (`files_sidebar_bar`): leading place/project switcher + drag space.
//!   - Main pane (`files_main_pane` / `files_main_bar`): floating transparent bar over the
//!     document with scroll-edge scrim, view switcher, project actions, and trailing captions.
//! - **Agent outer shell (`WorkspaceView::Agent`)**:
//!   - Agent sidebar column (`agent_sidebar_bar`): leading traffic-light drag inset
//!     and pure window drag strip (no buttons).
//!   - Main canvas (`agent_main_pane` / `agent_main_leading` / `agent_main_trailing`):
//!     Row-1 pane bar owned by `Workbench` (or `agent_main_bar` for CloudScreen / fallback)
//!     with top-right Computer toggle aligned flush with the Inspector Drawer header.
use super::{
    WindowChrome,
    window_frame::{app_menu, title_bar, window_controls},
};
use crate::{
    app::{
        panes::{PaneFrames, PaneLayout},
        right_sidebar::RightSidebar,
    },
    file_bench::host::DocumentEditor,
    geometry::Rect,
    theme::{self, metric},
    ui::{appearance::ActiveAppearance, scroll_edge},
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

/// Whether the headerless Files main pane's floating top bar displays the active
/// document's name (kept wired for quick re-enabling).
const SHOW_DOCUMENT_TITLE: bool = false;

impl WindowChrome {
    // -------------------------------------------------------- Files outer shell

    /// Files-shell Explorer column's top 40px bar without a Header: native
    /// leading inset, optional in-window app menu, compact place / project
    /// switchers, and remaining drag space.
    pub(in crate::app) fn files_sidebar_bar(&self, width: f32, rail: f32, cx: &App) -> AnyElement {
        let menu = (rail == 0.).then(|| app_menu::render(cx)).flatten();
        h_flex()
            .h(px(theme::HEADER))
            .w(px(width))
            .flex_shrink_0()
            .overflow_hidden()
            .items_center()
            .pl(px(title_bar::leading_inset(rail)))
            .pr(px(metric::TITLEBAR_CONTENT_END))
            .gap(px(2.))
            .children(menu)
            .when(self.shows_project(), |d| {
                d.child(self.project_context(self.rail, true, cx))
            })
            .child(
                title_bar::drag_area("header-drag-sidebar")
                    .flex_1()
                    .min_w_0(),
            )
            .into_any_element()
    }

    #[allow(dead_code)]
    fn document_title(&self, left_pad: f32, cx: &App) -> Option<AnyElement> {
        if self.session.opening || self.owners.cloud.read(cx).screen_shown(cx) {
            return None;
        }
        let docs = self.owners.docs.read(cx);
        let relative = docs
            .loading_active_pane()
            .filter(|(_, remote)| *remote)
            .map(|(p, _)| p)
            .or_else(|| docs.opened().map(|(_, p)| p))?;
        let name = relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| relative.to_string_lossy().into_owned());
        if name.is_empty() {
            return None;
        }
        let full = relative.to_string_lossy().into_owned();
        let t = cx.palette();
        let ty = theme::ty().header;
        let conventions = crate::platform::conventions::Conventions::current();
        Some(
            h_flex()
                .id("header-document-title")
                .debug_selector(|| "header-document-title".into())
                .window_control_area(WindowControlArea::Drag)
                .cursor(CursorStyle::Arrow)
                .h_full()
                .min_w_0()
                .flex_shrink(1.)
                .pl(px(left_pad))
                .pr(px(6.))
                .text_color(t.muted)
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .when(!conventions.native_nonclient_window_controls, |d| {
                    d.on_mouse_down(MouseButton::Left, |e, window, _| {
                        if e.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                    .on_mouse_down(MouseButton::Right, |e, window, _| {
                        window.show_window_menu(e.position);
                    })
                })
                .when(full != name, |d| {
                    d.tooltip(crate::ui::components::tooltip(full))
                })
                .child(
                    div()
                        .id("header-document-name")
                        .debug_selector(|| "header-document-name".into())
                        .min_w_0()
                        .truncate()
                        .when(super::HEADER_TEXT_OPTICAL_Y != 0., |d| {
                            d.relative().top(px(super::HEADER_TEXT_OPTICAL_Y))
                        })
                        .child(name),
                )
                .into_any_element(),
        )
    }

    /// Files-shell main pane's top 40px bar without a Header.
    pub(in crate::app) fn files_main_bar(
        &self,
        leading: bool,
        captions: bool,
        rail: f32,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let trailing_controls = captions
            .then(|| window_controls::render(window, cx))
            .flatten();
        let has_trailing_controls = trailing_controls.is_some();
        let tabs = self.project_tabs(cx);
        let with_tabs = tabs.is_some();
        let doc_title = (SHOW_DOCUMENT_TITLE && !with_tabs)
            .then(|| self.document_title(if leading { 6. } else { 14. }, cx))
            .flatten();
        let (leading_doc, editor_doc) = if leading {
            (doc_title, None)
        } else {
            (None, doc_title)
        };
        let actions = self.project_actions(cx);
        let members = (!self.session.opening || self.session.cloud_opening)
            .then(|| self.owners.cloud.read(cx).members_control(cx))
            .flatten();
        let livery_strip = self.titlebar_livery(cx).map(|livery| {
            div()
                .debug_selector(|| "header-livery-strip".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(3.))
                .child(crate::ui::livery::LiverySurface::new(livery.spec).preview_mode(true))
        });
        let menu = (leading && rail == 0.)
            .then(|| app_menu::render(cx))
            .flatten();
        let shows_project = self.shows_project();
        let drag = title_bar::drag_area("header-drag")
            .when(!with_tabs, |d| d.flex_1())
            .when(with_tabs, |d| {
                d.w(px(metric::TITLEBAR_DRAG_MIN_WIDTH)).flex_shrink_0()
            })
            .min_w(px(metric::TITLEBAR_DRAG_MIN_WIDTH));
        h_flex()
            .relative()
            .h(px(theme::HEADER))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .children(livery_strip)
            .when(leading, |d| {
                d.child(
                    h_flex()
                        .h_full()
                        .min_w_0()
                        .flex_shrink(1.)
                        .pl(px(title_bar::leading_inset(rail)))
                        .gap(px(2.))
                        .children(menu)
                        .child(self.expand_explorer())
                        .when(shows_project, |d| {
                            d.child(self.project_context(self.rail, true, cx))
                        })
                        .when_some(leading_doc, |d, title| {
                            d.when(shows_project, |d| {
                                d.child(crate::app::header::action_divider(cx))
                            })
                            .child(title)
                        }),
                )
            })
            .when_some(editor_doc, |d, title| d.child(title))
            .when_some(tabs, |d, tabs| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(!leading, |d| d.pl(px(metric::TITLEBAR_CONTENT_END)))
                        .child(tabs),
                )
            })
            .child(drag)
            .child(
                h_flex()
                    .h_full()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(if has_trailing_controls {
                        metric::TITLEBAR_CAPTION_ACTIONS_GAP
                    } else {
                        metric::TITLEBAR_CONTENT_END
                    }))
                    .children(members)
                    .children(actions),
            )
            .children(trailing_controls)
            .into_any_element()
    }

    // -------------------------------------------------------- Agent outer shell

    /// Agent-shell left sidebar's top 40px bar without a Header: traffic-light
    /// drag clearance and pure drag strip (no buttons, no bottom divider).
    pub(in crate::app) fn agent_sidebar_bar(&self, width: f32, rail: f32, _cx: &App) -> AnyElement {
        h_flex()
            .h(px(theme::HEADER))
            .w(px(width))
            .flex_shrink_0()
            .overflow_hidden()
            .items_center()
            .child(
                title_bar::drag_area("header-drag-sidebar-leading")
                    .w(px(title_bar::leading_inset(rail)))
                    .flex_shrink_0(),
            )
            .child(
                title_bar::drag_area("header-drag-sidebar")
                    .flex_1()
                    .min_w_0(),
            )
            .into_any_element()
    }

    /// Agent-shell leading window controls placed at the start of Row 1 when
    /// the left Agent sidebar is collapsed.
    pub(in crate::app) fn agent_main_leading(&self, rail: f32, cx: &App) -> AnyElement {
        let menu = (rail == 0.).then(|| app_menu::render(cx)).flatten();
        let shows_project = self.shows_project();
        h_flex()
            .h_full()
            .flex_shrink_0()
            .items_center()
            .pr(px(4.))
            .gap(px(2.))
            .child(
                title_bar::drag_area("header-drag-leading")
                    .w(px(title_bar::leading_inset(rail)))
                    .flex_shrink_0(),
            )
            .children(menu)
            .child(self.toggle_sidebar_button(false))
            .when(shows_project, |d| {
                d.child(self.project_context(self.rail, true, cx))
            })
            .into_any_element()
    }

    /// Agent-shell trailing controls placed at the end of Row 1 in the main
    /// chat column while the right Computer Drawer is settled closed
    /// (`top.right_phase.is_settled_closed()`): the active computer's logo
    /// trigger and optional client-rendered window caption controls. On Frame 0
    /// of opening (`PanePhase::Opening`), the trigger disappears immediately;
    /// during `PanePhase::Closing`, it waits until the drawer settles `Closed`
    /// before fading in.
    pub(in crate::app) fn agent_main_trailing(
        &self,
        top: crate::app::views::TopChromeState,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let trailing_controls = top
            .captions
            .then(|| window_controls::render(window, cx))
            .flatten();
        let show_right_toggle = top.right_phase.is_settled_closed();
        if !show_right_toggle && trailing_controls.is_none() {
            return None;
        }
        let pad_right = if trailing_controls.is_some() {
            metric::TITLEBAR_CAPTION_ACTIONS_GAP
        } else {
            metric::TITLEBAR_CONTENT_END
        };
        Some(
            h_flex()
                .h_full()
                .flex_shrink_0()
                .items_center()
                .when(show_right_toggle, |d| {
                    d.child(
                        h_flex()
                            .h_full()
                            .items_center()
                            .gap(px(6.))
                            .pr(px(pad_right))
                            .child(self.toggle_right_sidebar_button(cx)),
                    )
                })
                .children(trailing_controls)
                .into_any_element(),
        )
    }

    /// Agent-shell fallback top 40px bar when the main canvas does not own Row
    /// 1 (e.g. Cloud Computer screen or an empty single-tab canvas).
    pub(in crate::app) fn agent_main_bar(
        &self,
        leading: bool,
        captions: bool,
        rail: f32,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let trailing_controls = captions
            .then(|| window_controls::render(window, cx))
            .flatten();
        let show_right_toggle = self.owners.panes.read(cx).right_phase().is_settled_closed();
        let pad_right = if trailing_controls.is_some() {
            metric::TITLEBAR_CAPTION_ACTIONS_GAP
        } else {
            metric::TITLEBAR_CONTENT_END
        };
        let livery_strip = self.titlebar_livery(cx).map(|livery| {
            div()
                .debug_selector(|| "header-livery-strip".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(3.))
                .child(crate::ui::livery::LiverySurface::new(livery.spec).preview_mode(true))
        });
        h_flex()
            .relative()
            .h(px(theme::HEADER))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .children(livery_strip)
            .when(leading, |d| d.child(self.agent_main_leading(rail, cx)))
            .child(
                title_bar::drag_area("header-drag")
                    .flex_1()
                    .min_w(px(metric::TITLEBAR_DRAG_MIN_WIDTH)),
            )
            .when(show_right_toggle, |d| {
                d.child(
                    h_flex()
                        .h_full()
                        .items_center()
                        .gap(px(6.))
                        .pr(px(pad_right))
                        .child(self.toggle_right_sidebar_button(cx)),
                )
            })
            .children(trailing_controls)
            .into_any_element()
    }
}

/// Per-frame pane chrome context when a project window runs without a Header.
#[derive(Clone, Copy)]
pub(in crate::app) struct PaneChrome<'a> {
    pub chrome: &'a Entity<WindowChrome>,
    pub panes: &'a Entity<PaneLayout>,
    pub start: Option<Rect>,
    pub end_open: bool,
    pub rail: f32,
}

impl<'a> PaneChrome<'a> {
    pub(in crate::app) fn new(
        chrome: &'a Entity<WindowChrome>,
        panes: &'a Entity<PaneLayout>,
        frames: &PaneFrames,
        rail: f32,
    ) -> Self {
        Self {
            chrome,
            panes,
            start: frames.start,
            end_open: frames.end.is_some(),
            rail,
        }
    }

    fn visible_start_width(self, plane: Rect, cx: &App) -> f32 {
        if self.panes.read(cx).explorer().open {
            self.start.map_or(plane.w, |r| r.w)
        } else {
            plane.w
        }
    }

    /// Files-shell left Explorer column top bar.
    pub(in crate::app) fn files_sidebar_bar(self, plane: Rect, cx: &App) -> AnyElement {
        let visible = self.visible_start_width(plane, cx);
        self.chrome.read(cx).files_sidebar_bar(visible, self.rail, cx)
    }

    /// Agent-shell left Agent sidebar column top bar.
    pub(in crate::app) fn agent_sidebar_bar(self, plane: Rect, cx: &App) -> AnyElement {
        let visible = self.visible_start_width(plane, cx);
        self.chrome.read(cx).agent_sidebar_bar(visible, self.rail, cx)
    }

    /// Files-shell main pane without a Header: `content` runs full-height from
    /// `y = 0` so documents scroll seamlessly underneath a bottom-transparent
    /// gradient scrim and floating transparent 40px top bar.
    pub(in crate::app) fn files_main_pane(
        self,
        leading: bool,
        content: AnyElement,
        front: Option<Entity<DocumentEditor>>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let is_cloud_screen = front.is_none();
        let scrim = front.map(|front| header_scrim(front, cx));
        let body = if is_cloud_screen {
            div().size_full().pt(px(theme::HEADER)).child(content)
        } else {
            div().size_full().child(content)
        };
        div()
            .relative()
            .size_full()
            .bg(cx.palette().canvas)
            .child(body)
            .children(scrim)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(theme::HEADER))
                    .occlude()
                    .cursor(CursorStyle::Arrow)
                    .child(self.chrome.read(cx).files_main_bar(
                        leading,
                        !self.end_open,
                        self.rail,
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// Agent-shell main pane without a Header: when `owns_top_bar` is true
    /// (the Agent Workbench renders its own Row-1 pane bar), `content` runs
    /// straight from `y = 0`. Otherwise (Cloud Computer screen or single-tab
    /// fallback), `content` sits below `agent_main_bar`.
    pub(in crate::app) fn agent_main_pane(
        self,
        leading: bool,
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
            .child(div().size_full().pt(px(theme::HEADER)).child(content))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(theme::HEADER))
                    .occlude()
                    .cursor(CursorStyle::Arrow)
                    .child(self.chrome.read(cx).agent_main_bar(
                        leading,
                        !self.end_open,
                        self.rail,
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// The right sidebar pane without a Header: straight from `y = 0` on
    /// macOS, or below a 40px drag + window-caption bar on Windows / Linux CSD.
    pub(in crate::app) fn end_pane(
        self,
        content: AnyElement,
        surface_bg: Rgba,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let Some(controls) = window_controls::render(window, cx) else {
            return content;
        };
        v_flex()
            .size_full()
            .bg(surface_bg)
            .child(
                h_flex()
                    .h(px(theme::HEADER))
                    .w_full()
                    .flex_shrink_0()
                    .child(title_bar::drag_area("header-drag-end").flex_1().min_w_0())
                    .child(controls),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }
}

/// Resolves the live `CloudScreen` stage rectangle for this frame:
/// - IDE View (`!is_agent`): covers `editor_body` on the main canvas.
/// - ADE View (`is_agent`): lives inside the right `ContextDrawer` body only
///   while the right drawer is visible on `Surface::Screen`.
pub(in crate::app) fn screen_stage(
    is_agent: bool,
    screen_in_drawer: bool,
    editor_body: Rect,
    auxiliary: Rect,
    headerless: bool,
    drawer_header_h: f32,
    window: &Window,
    cx: &App,
) -> Option<Rect> {
    if !is_agent {
        return Some(editor_body);
    }
    screen_in_drawer.then(|| {
        end_drawer_body(auxiliary, headerless, drawer_header_h, window, cx)
    })
}

/// The right Context Drawer body rect below any Windows/Linux headerless window
/// controls bar and below the drawer's own top resource-tab bar (`drawer_header_h`).
pub(in crate::app) fn end_drawer_body(
    auxiliary: Rect,
    headerless: bool,
    drawer_header_h: f32,
    window: &Window,
    cx: &App,
) -> Rect {
    let caption_h = if headerless && window_controls::render(window, cx).is_some() {
        theme::HEADER
    } else {
        0.
    };
    let top_inset = caption_h + drawer_header_h;
    let left_inset = theme::metric::PEER_DIVIDER_WIDTH;
    Rect::new(
        auxiliary.x + left_inset,
        auxiliary.y + top_inset,
        (auxiliary.w - left_inset).max(0.),
        (auxiliary.h - top_inset).max(0.),
    )
}

/// The right sidebar's column. While a project opens its Agent and Git are
/// not bound to it yet, so the column waits in its place in its own ground.
pub(in crate::app) fn end_column(
    bar: Option<PaneChrome>,
    sidebar: &Entity<RightSidebar>,
    opening: bool,
    headerless: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let (content, surface_bg) = if opening {
        (waiting_end(headerless, cx), cx.palette().auxiliary())
    } else {
        (
            sidebar.clone().into_any_element(),
            sidebar.read(cx).surface_bg(cx),
        )
    };
    match bar {
        Some(bar) => bar.end_pane(content, surface_bg, window, cx),
        None => content,
    }
}

/// The waiting right sidebar column; without a Header its top still moves
/// the window.
fn waiting_end(headerless: bool, cx: &App) -> AnyElement {
    v_flex()
        .id("right-sidebar-waiting")
        .debug_selector(|| "right-sidebar-waiting".into())
        .size_full()
        .bg(cx.palette().auxiliary())
        .when(headerless, |d| {
            d.child(
                title_bar::drag_area("header-drag-end-waiting")
                    .w_full()
                    .h(px(theme::HEADER))
                    .flex_shrink_0(),
            )
        })
        .into_any_element()
}

/// The content region of the main pane below its 40px top bar when running
/// without a Header (where notices and the Cloud Computer screen's stage sit).
pub(in crate::app) fn editor_body(editor: Rect, headerless: bool) -> Rect {
    if !headerless {
        return editor;
    }
    Rect::new(
        editor.x,
        editor.y + theme::HEADER,
        editor.w,
        (editor.h - theme::HEADER).max(0.),
    )
}

/// Smooth top-to-bottom floating header scrim over the document (Files shell).
fn header_scrim(front: Entity<DocumentEditor>, cx: &App) -> impl IntoElement {
    let canvas_ground = cx.palette().canvas;
    let height = scroll_edge::FLOATING_HEADER_SCRIM;
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (_, pinned) = front.read(cx).scroll_state(cx);
            if !pinned {
                scroll_edge::paint_header_scrim(window, bounds, canvas_ground);
            }
        },
    )
    .absolute()
    .left_0()
    .right_0()
    .top_0()
    .h(px(height))
}
