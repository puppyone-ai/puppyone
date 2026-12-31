//! True top-level outer shell switch (`WorkspaceView::Files` → **IDE Shell**
//! vs `WorkspaceView::Agent` → **ADE Shell**) over shared headless runtime
//! kernels (`AgentCore`, `ContextCore`, `CloudCore`).
//!
//! Each top-level shell is a standalone stateless renderer taking explicit
//! kernel entity handles so `Shell` (`src/app/mod.rs`) stays a lean composition
//! root (`<= 800` lines), switching views never recreates or interrupts
//! underlying kernels, and IDE-only chrome (`ProjectSwitcherRail`,
//! `project_context`, `HeaderCoachmarks`, `ProjectActions`, IDE `editor_body`
//! notices) is structurally unable to leak into ADE View.
use super::{
    agent_sidebar::{AgentSidebar, AgentSidebarColumn},
    at, chrome, editor_area, explorer, fill, home, panes, project, right_sidebar, sidebar,
    window_cloud,
};
use crate::features::{agent_bench::AgentBench, settings::WorkspaceView};
use crate::geometry::Rect;
use crate::ui::components::FloatingNotice;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

/// Per-frame layout parameters shared by both outer shell renderers.
pub(super) struct ViewFrame<'a> {
    pub w: f32,
    pub h: f32,
    pub home: bool,
    pub opening: bool,
    pub headerless: bool,
    pub rail: f32,
    pub plane: Option<Rect>,
    pub layout: panes::Layout,
    pub panes: &'a panes::PaneFrames,
}

/// Live / flying `MachineScreen` overlays computed for the current frame.
pub(super) struct ScreenLayers {
    pub live: Option<AnyElement>,
    pub flying: Option<AnyElement>,
}

impl ScreenLayers {
    pub(super) fn new(screen: Option<AnyElement>, floating: bool) -> Self {
        let (live, flying) = if floating {
            (None, screen)
        } else {
            (screen, None)
        };
        Self { live, flying }
    }
}

/// Shared handles needed to render the complete Context-first **IDE Shell**
/// (`WorkspaceView::Files`).
pub(super) struct IdeShellHandles<'a> {
    pub chrome: &'a Entity<chrome::WindowChrome>,
    pub panes: &'a Entity<panes::PaneLayout>,
    pub home: &'a Entity<home::Homepage>,
    pub project: &'a Entity<project::ProjectLifecycle>,
    pub explorer: &'a Entity<explorer::Explorer>,
    pub explorer_session: &'a Entity<explorer::ExplorerSession>,
    pub editor: &'a Entity<editor_area::EditorArea>,
    pub sidebar: &'a Entity<right_sidebar::RightSidebar>,
    pub cloud: &'a Entity<window_cloud::WindowCloud>,
    pub footer: sidebar::SidebarFooter,
    pub folder_notices: Vec<FloatingNotice>,
}

/// Shared per-frame Row-1 chrome snapshot read by `AgentBench`'s top-chrome
/// provider (ADE View only; `rail` is structurally absent because ADE View
/// never hosts IDE's `ProjectSwitcherRail`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::app) struct TopChromeState {
    pub window_top: bool,
    pub leading: bool,
    pub captions: bool,
    pub right_phase: panes::PanePhaseKind,
    pub home_chat: bool,
}

/// Shared handles needed to render the complete Agent-first **ADE Shell**
/// (`WorkspaceView::Agent`).
pub(super) struct AdeShellHandles<'a> {
    pub overview_main: Option<AnyElement>,
    pub overview_end: Option<super::overview::EndSurface>,
    pub template: super::template_view::Frame,
    pub chrome: &'a Entity<chrome::WindowChrome>,
    pub panes: &'a Entity<panes::PaneLayout>,
    pub project: &'a Entity<project::ProjectLifecycle>,
    pub sessions: &'a Entity<super::sessions::Sessions>,
    pub agent_sidebar: &'a Entity<AgentSidebar>,
    pub agent_bench: &'a Entity<AgentBench>,
    pub explorer_session: &'a Entity<explorer::ExplorerSession>,
    pub editor: &'a Entity<editor_area::EditorArea>,
    pub sidebar: &'a Entity<right_sidebar::RightSidebar>,
    pub cloud: &'a Entity<window_cloud::WindowCloud>,
    pub bench_top_state: &'a Rc<Cell<TopChromeState>>,
    pub preview_open: bool,
    pub folder_notices: Vec<FloatingNotice>,
}

/// Installs or clears the Row-1 top-chrome provider on `AgentBench`.
/// Active only in `WorkspaceView::Agent` (never in `Files` view or File Mode),
/// routed strictly through [`chrome::ade::AdeChrome`].
pub(super) fn install_agent_bench_top_chrome(
    agent_bench: &Entity<AgentBench>,
    chrome: &Entity<chrome::WindowChrome>,
    top_state: &Rc<Cell<TopChromeState>>,
    enabled: bool,
    cx: &mut App,
) {
    if !enabled {
        agent_bench.update(cx, |bench, cx| bench.set_top_chrome(None, cx));
        return;
    }
    let top_state = top_state.clone();
    let chrome_weak = chrome.downgrade();
    agent_bench.update(cx, |bench, cx| {
        bench.set_top_chrome(
            Some(Rc::new(move |width, window, cx| {
                let top = top_state.get();
                if !top.window_top {
                    return crate::features::agent_bench::WindowTopChrome::default();
                }
                let leading_el = top
                    .leading
                    .then(|| {
                        chrome_weak
                            .read_with(cx, |c, cx| c.ade().main_leading(cx))
                            .ok()
                    })
                    .flatten();
                let trailing_el = chrome_weak
                    .read_with(cx, |c, cx| c.ade().main_trailing(top, width, window, cx))
                    .ok()
                    .flatten();
                crate::features::agent_bench::WindowTopChrome {
                    window_top: true,
                    leading: leading_el,
                    trailing: trailing_el,
                }
            })),
            cx,
        );
    });
}

/// Complete **IDE Shell** (`WorkspaceView::Files`):
/// - Body: `ExplorerColumn` + `EditorArea`/`MachineScreen` + `FilesRightShell`
/// - Chrome: IDE `Header` (or headerless seam bars), `ProjectSwitcherRail`,
///   `ProjectActions`, `HeaderCoachmarks`
/// - Overlays: Homepage, IDE opening preparation overlay, editor-body notices
pub(super) fn render_ide_shell(
    handles: IdeShellHandles<'_>,
    frame: ViewFrame<'_>,
    screens: ScreenLayers,
    window: &mut Window,
    cx: &App,
) -> Vec<AnyElement> {
    let mut layers = Vec::with_capacity(12);
    let footer = handles.footer;
    layers.push(render_files_body(
        handles.chrome,
        handles.panes,
        handles.explorer,
        handles.editor,
        handles.sidebar,
        handles.cloud,
        footer,
        &frame,
        window,
        cx,
    ));
    if let Some(live) = screens.live {
        layers.push(live);
    }
    if frame.home {
        layers.push(handles.home.clone().into_any_element());
    }
    let chrome_read = handles.chrome.read(cx);
    if chrome_read.rail_shown_for(WorkspaceView::Files) && !frame.home {
        layers.push(
            chrome_read
                .rail(frame.h, frame.headerless, cx)
                .into_any_element(),
        );
    }
    if frame.opening {
        let explorer_rect = handles
            .panes
            .read(cx)
            .explorer()
            .open
            .then_some(frame.layout.explorer);
        let auxiliary = frame.panes.end.is_some().then_some(frame.layout.auxiliary);
        if let Some(prep) = handles.project.read(cx).preparation(
            frame.w,
            frame.h,
            explorer_rect,
            auxiliary,
            frame.layout.editor,
            cx,
        ) {
            layers.push(prep.into_any_element());
        }
    }
    if !frame.headerless {
        layers.push(
            at(frame.layout.header)
                .child(handles.chrome.clone())
                .into_any_element(),
        );
    }
    if !frame.home {
        layers.extend(
            panes::edges(handles.panes, frame.panes, frame.w, frame.rail, window, cx)
                .into_iter()
                .map(IntoElement::into_any_element),
        );
    }
    if let Some(flying) = screens.flying {
        layers.push(flying);
    }
    if !frame.home && !frame.opening {
        let editor_body = chrome::seam::editor_body(frame.layout.editor, frame.headerless);
        let end = frame.w - frame.layout.editor.right();
        let project_weak = handles.project.downgrade();
        if let Some(n) =
            handles
                .project
                .read(cx)
                .notices(editor_body, end, handles.folder_notices, project_weak)
        {
            layers.push(n);
        }
        if let Some(n) = handles.editor.read(cx).notices(editor_body, end, cx) {
            layers.push(n.into_any_element());
        }
        let ew = frame.layout.explorer.w;
        if let Some(n) =
            explorer::clipboard_notice::stack(handles.explorer_session, frame.w, ew, cx)
        {
            layers.push(n.into_any_element());
        }
        if let Some(n) = handles.cloud.read(cx).import_notice_stack(frame.w, ew, cx) {
            layers.push(n.into_any_element());
        }
    }
    let chrome_read = handles.chrome.read(cx);
    layers.push(chrome_read.project_actions.clone().into_any_element());
    layers.push(chrome_read.coachmarks.clone().into_any_element());
    layers
}

/// Complete **ADE Shell** (`WorkspaceView::Agent`):
/// - Body: `AgentSidebarColumn` + global `AgentBench` + right `ContextDrawer`
/// - Chrome: strictly [`chrome::ade::AdeChrome`] (sidebar toggle, app update
///   notice and `ComputerMark` drawer trigger). Zero `ProjectSwitcherRail`, zero
///   `project_context`, zero `HeaderCoachmarks`, zero active-workspace `ProjectActions`.
/// - Overlays: non-silent opening and drawer-scoped file/clipboard/import
///   notices. Homepage and its project actions belong to IDE only.
///
/// Returns `(layers, bench_has_header)`.
pub(super) fn render_ade_shell(
    mut handles: AdeShellHandles<'_>,
    frame: ViewFrame<'_>,
    screens: ScreenLayers,
    window: &mut Window,
    cx: &App,
) -> (Vec<AnyElement>, bool) {
    debug_assert!(!frame.home, "only the IDE shell can show Home");
    debug_assert_eq!(
        frame.rail, 0.,
        "ADE Shell never reserves IDE ProjectSwitcherRail width"
    );
    let mut layers = Vec::with_capacity(10);
    let drawer = handles.overview_end.as_ref().is_none_or(|end| end.drawer);
    let (body, bench_has_header) = render_agent_body(&mut handles, &frame, window, cx);
    layers.push(body);
    if let Some(live) = screens.live {
        layers.push(live);
    }
    if frame.opening {
        let explorer_rect = handles
            .panes
            .read(cx)
            .explorer()
            .open
            .then_some(frame.layout.explorer);
        let auxiliary = frame.panes.end.is_some().then_some(frame.layout.auxiliary);
        if let Some(prep) = handles.project.read(cx).preparation(
            frame.w,
            frame.h,
            explorer_rect,
            auxiliary,
            frame.layout.editor,
            cx,
        ) {
            layers.push(prep.into_any_element());
        }
    }
    if !frame.headerless {
        layers.push(
            at(frame.layout.header)
                .child(handles.chrome.clone())
                .into_any_element(),
        );
    }
    if handles.template.standard {
        layers.extend(
            panes::edges(handles.panes, frame.panes, frame.w, 0., window, cx)
                .into_iter()
                .map(IntoElement::into_any_element),
        );
    }
    if let Some(flying) = screens.flying {
        layers.push(flying);
    }
    if !frame.opening {
        if frame.panes.end.is_some() && drawer {
            let drawer_body = chrome::seam::end_drawer_body(
                frame.layout.auxiliary,
                frame.headerless,
                handles.sidebar.read(cx).header_height(cx),
                window,
                cx,
            );
            let drawer_end = (frame.w - drawer_body.right()).max(0.);
            let project_weak = handles.project.downgrade();
            if let Some(n) = handles.project.read(cx).notices(
                drawer_body,
                drawer_end,
                handles.folder_notices,
                project_weak,
            ) {
                layers.push(n);
            }
            if handles.preview_open
                && let Some(n) = handles.editor.read(cx).notices(drawer_body, drawer_end, cx)
            {
                layers.push(n.into_any_element());
            }
        }
        if let Some(n) =
            explorer::clipboard_notice::stack(handles.explorer_session, frame.w, 0., cx)
        {
            layers.push(n.into_any_element());
        }
        if let Some(n) = handles.cloud.read(cx).import_notice_stack(frame.w, 0., cx) {
            layers.push(n.into_any_element());
        }
    }
    (layers, bench_has_header)
}

/// Puppy One's Context-first (`Files`) three-pane body:
/// - Start: `ExplorerColumn` (`Explorer` + `SidebarFooter`)
/// - Main: `EditorArea` (or `MachineScreen`) with floating scrim bar
/// - End: `RightSidebar` rendering `FilesRightShell` (`AgentBench` / `Git` / `CloudHistory`)
#[allow(clippy::too_many_arguments)]
fn render_files_body(
    chrome: &Entity<chrome::WindowChrome>,
    panes_entity: &Entity<panes::PaneLayout>,
    explorer: &Entity<explorer::Explorer>,
    editor: &Entity<editor_area::EditorArea>,
    sidebar: &Entity<right_sidebar::RightSidebar>,
    cloud: &Entity<window_cloud::WindowCloud>,
    footer: sidebar::SidebarFooter,
    frame: &ViewFrame<'_>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let bar = frame
        .headerless
        .then(|| chrome::seam::PaneChrome::new(chrome, panes_entity, frame.panes, frame.rail));
    let mut stack = panes::PaneStack::new();
    if let Some(mut plane) = frame.plane {
        let visible = frame.panes.start.unwrap_or(plane);
        // Only the IDE file tree keeps its cached rows behind the editor
        // while narrowing. Agent sidebar headings and chats reflow live.
        let panes = panes_entity.read(cx);
        if panes.dragging() == Some(panes::Side::Start) && panes.explorer().open {
            plane.w = plane.w.max(panes.explorer().width);
        }
        let column = sidebar::ExplorerColumn::new(explorer.clone())
            .header(bar.map(|b| b.files_sidebar_bar(plane, cx)))
            .footer(footer);
        stack = stack.start(plane, visible, column);
    }
    if !frame.home
        && let Some(visible) = frame.panes.end
    {
        let end =
            chrome::seam::end_column(bar, sidebar, frame.opening, frame.headerless, window, cx);
        stack = stack.end(frame.layout.auxiliary, visible, end);
    }
    let screen_shown = !frame.home && cloud.read(cx).screen_shown(cx);
    let main = if screen_shown {
        cloud.read(cx).screen.clone().into_any_element()
    } else {
        editor.clone().into_any_element()
    };
    let main = if let Some(b) = bar {
        let front = (!screen_shown).then(|| editor.read(cx).front.clone());
        b.files_main_pane(frame.plane.is_none(), main, front, window, cx)
    } else {
        main
    };
    let main = at(frame.layout.editor)
        .when(frame.home, |d| d.invisible())
        .child(main);
    stack.main(frame.layout.editor, main).into_any_element()
}

/// Each appearance owns the Agent root. Default places these mounts side by side.
/// - Start: `AgentSidebarColumn` (`AgentSidebar` backed by `Sessions`)
/// - Main: `AgentBench` (cards & split panes), workspace notice or All computers
/// - End: `RightSidebar` rendering `ContextDrawer` (`Screen | Files`) outside the overview
fn render_agent_body(
    handles: &mut AdeShellHandles<'_>,
    frame: &ViewFrame<'_>,
    window: &mut Window,
    cx: &App,
) -> (AnyElement, bool) {
    let bar = frame
        .headerless
        .then(|| chrome::seam::PaneChrome::new(handles.chrome, handles.panes, frame.panes, 0.));
    // Resolve the native slot once, before either layout places it. Hidden
    // editors retain their entity and draft, but have no input or paint path.
    let chat_notice = handles.sessions.read(cx).chat_notice(cx);
    let notice = chat_notice.as_ref().map(|message| {
        use super::sessions::ChatNotice;
        use crate::ui::appearance::ActiveAppearance;
        let t = cx.palette();
        let base = div()
            .id("ade-workspace-notice")
            .debug_selector(|| "ade-workspace-notice".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6();
        match message {
            ChatNotice::Status(text) => base.text_color(t.ink_secondary()).text_sm().child(*text),
            ChatNotice::Connection {
                platform,
                name,
                reason,
                generation,
            } => {
                use crate::ui::components::{Button, ButtonVariant, ComputerMark};
                let identity = super::agent_sidebar::peer_identity(platform, name);
                let sessions = handles.sessions.downgrade();
                let generation = *generation;
                base.flex_col()
                    .gap(px(12.))
                    .text_size(px(crate::theme::ty().left.content + 1.))
                    .text_color(t.text)
                    .child(
                        ComputerMark::from_identity(&identity)
                            .size(44.)
                            .ink(t.ink_faint(), t.dark),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_color(t.muted)
                            .max_w(px(340.))
                            .child(reason.clone()),
                    )
                    .child(
                        div().debug_selector(|| "ade-remote-retry".into()).child(
                            Button::new("ade-retry-access")
                                .variant(ButtonVariant::Secondary)
                                .label(crate::localization::t("common.action.retry"))
                                .on_click(move |_, _, cx| {
                                    let _ = sessions.update(cx, |_, cx| {
                                        cx.emit(super::sessions::SessionsEvent::RetryRemote {
                                            generation,
                                        });
                                    });
                                }),
                        ),
                    )
            }
            ChatNotice::Offline { platform, name } => {
                let identity = super::agent_sidebar::peer_identity(platform, name);
                base.flex_col()
                    .gap(px(12.))
                    .text_color(t.muted)
                    .text_size(px(crate::theme::ty().left.content + 1.))
                    .child(
                        crate::ui::components::ComputerMark::from_identity(&identity)
                            .size(44.)
                            .ink(t.ink_faint(), t.dark),
                    )
                    .child(crate::localization::tf(
                        "hosts.home.computerOffline",
                        &[("host", name.as_str().into())],
                    ))
            }
        }
        .into_any_element()
    });
    let overview_main = handles.overview_main.is_some();
    let overview_end = handles.overview_end.as_ref().is_some_and(|end| end.home);
    let mut end_surface = handles.overview_end.take().map(|end| match bar {
        Some(bar) if !end.home => bar.end_pane(
            end.content,
            handles.sidebar.read(cx).surface_bg(cx),
            window,
            cx,
        ),
        _ => end.content,
    });
    let notice = handles.overview_main.take().or(notice);
    // Both standard and custom layouts can delegate Row 1 to AgentBench.
    let next_top_state = TopChromeState {
        window_top: frame.headerless,
        leading: frame.plane.is_none(),
        captions: frame.panes.end.is_none(),
        right_phase: frame.panes.end_phase.kind(),
        home_chat: overview_end,
    };
    let top_changed = handles.bench_top_state.replace(next_top_state) != next_top_state;
    let template = &mut handles.template;
    if !template.standard && !frame.opening {
        use po_ui_templates::ui::Kind;
        let mut main =
            Some(notice.unwrap_or_else(|| handles.agent_bench.clone().into_any_element()));
        let mut sidebar =
            Some(AgentSidebarColumn::new(handles.agent_sidebar.clone()).into_any_element());
        let mut end = end_surface.take().or_else(|| {
            frame.panes.end.map(|_| {
                chrome::seam::end_column(
                    bar,
                    handles.sidebar,
                    frame.opening,
                    frame.headerless,
                    window,
                    cx,
                )
                .into_any_element()
            })
        });
        let meta = handles.agent_sidebar.read(cx).template_labels(
            window.window_handle().window_id().as_u64(),
            &template.scene.root,
            cx,
        );
        let body = if let Some(render) = template.native {
            // The mounted entities fill their parent. Give them the same
            // visible widths as the native stack so a plain flex row leaves
            // room for the workbench. Authors may style either container.
            let pane = |width: f32, child: AnyElement| {
                div()
                    .flex_none()
                    .w(px(width))
                    .h_full()
                    .overflow_hidden()
                    .child(child)
            };
            let mut ui = po_ui_templates::native::Ui {
                sidebar: frame.plane.map(|plane| {
                    pane(
                        frame.panes.start.unwrap_or(plane).w,
                        sidebar.take().unwrap(),
                    )
                }),
                workbench: main.take(),
                panels: std::mem::take(&mut template.panels),
                drawer: end
                    .take()
                    .zip(frame.panes.end)
                    .map(|(drawer, visible)| pane(visible.w, drawer)),
                dark: crate::ui::appearance::ActiveAppearance::is_dark(cx),
            };
            let body = render(&mut ui);
            // Only a mounted workbench has an implicit inspector. A standalone
            // dashboard can deliberately omit all three native columns.
            main = ui.workbench;
            if main.is_none() {
                end = ui.drawer.map(IntoElement::into_any_element);
            }
            body
        } else {
            let rendered = crate::features::ui_templates::draw_scene(
                &template.scene.root,
                Some((&template.open, template.accent)),
                |kind| match kind {
                    Kind::Sidebar => sidebar.take(),
                    Kind::Workbench | Kind::Chat(_) => main.take(),
                    Kind::Drawer => end.take(),
                    Kind::Panel(name) => template.panels.remove(name),
                    other => meta.element(other, cx),
                },
            );
            if main.is_some() {
                end = None;
            }
            rendered
        };
        let top = if frame.headerless {
            0.
        } else {
            crate::theme::HEADER
        };
        let mut root = div()
            .absolute()
            .top(px(top))
            .bottom_0()
            .left_0()
            .right_0()
            .overflow_hidden()
            .child(
                div()
                    .id(template.owner.unwrap_or("template-root"))
                    .absolute()
                    .inset_0()
                    .when(end.is_some(), |d| d.right(px(frame.layout.auxiliary.w)))
                    .overflow_hidden()
                    .child(body),
            );
        if let Some(drawer) = end {
            root = root.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(frame.layout.auxiliary.w))
                    .child(drawer),
            );
        }
        return (
            root.into_any_element(),
            main.is_none()
                && !overview_main
                && chat_notice.is_none()
                && handles.agent_bench.read(cx).has_top_header(),
        );
    }
    let mut stack = panes::PaneStack::new();
    if let Some(plane) = frame.plane {
        let visible = frame.panes.start.unwrap_or(plane);
        let column = AgentSidebarColumn::new(handles.agent_sidebar.clone())
            .header(bar.map(|b| b.agent_sidebar_bar(plane, cx)), visible.w);
        stack = stack.start(plane, visible, column);
    }
    if let Some(visible) = frame.panes.end {
        let end = end_surface.take().unwrap_or_else(|| {
            chrome::seam::end_column(
                bar,
                handles.sidebar,
                frame.opening,
                frame.headerless,
                window,
                cx,
            )
        });
        stack = stack.end(frame.layout.auxiliary, visible, end);
    }
    let agent_bench = handles.agent_bench.clone();
    let bench_has_header = notice.is_none() && agent_bench.read(cx).has_top_header();
    let main = if let Some(notice) = notice {
        notice
    } else if (top_changed && bench_has_header) || crate::web_host::has_live_page(window) {
        div().size_full().child(agent_bench).into_any_element()
    } else {
        agent_bench.cached(fill()).into_any_element()
    };
    let main = if let Some(b) = bar {
        b.agent_main_pane(
            frame.plane.is_none(),
            overview_end,
            main,
            overview_main || bench_has_header,
            window,
            cx,
        )
    } else {
        main
    };
    let main = at(frame.layout.editor).child(main);
    (
        stack.main(frame.layout.editor, main).into_any_element(),
        bench_has_header,
    )
}
