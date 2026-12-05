//! Distinct outer layout shells (`WorkspaceView::Files` vs `WorkspaceView::Agent`)
//! over shared first-class Context (`Explorer`, `EditorArea`, `SourceControl`,
//! `CloudHistory`, `WindowCloud`) and Agent (`AgentBench`, `Sessions`) kernels.
//!
//! Each outer shell is a standalone stateless renderer taking explicit kernel
//! entity handles so `Shell` stays a lean composition root and switching views
//! never recreates or interrupts underlying kernels.
use super::{
    agent_sidebar::{AgentSidebar, AgentSidebarColumn},
    at, chrome, editor_area, explorer, fill, panes, right_sidebar, sidebar, window_cloud,
};
use crate::features::agent_bench::AgentBench;
use crate::geometry::Rect;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

/// Per-frame layout parameters shared by both outer shell renderers.
pub(super) struct ViewFrame<'a> {
    pub home: bool,
    pub opening: bool,
    pub headerless: bool,
    pub rail: f32,
    pub plane: Option<Rect>,
    pub layout: panes::Layout,
    pub panes: &'a panes::PaneFrames,
}

/// Shared handles needed to render the Context-first (`Files`) outer shell.
pub(super) struct FilesShellHandles<'a> {
    pub chrome: &'a Entity<chrome::WindowChrome>,
    pub panes: &'a Entity<panes::PaneLayout>,
    pub explorer: &'a Entity<explorer::Explorer>,
    pub editor: &'a Entity<editor_area::EditorArea>,
    pub sidebar: &'a Entity<right_sidebar::RightSidebar>,
    pub cloud: &'a Entity<window_cloud::WindowCloud>,
    pub footer: sidebar::SidebarFooter,
}

/// Shared per-frame Row-1 chrome snapshot read by `AgentBench`'s top-chrome
/// provider (replaces the positional tuple with explicit `PanePhase`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::app) struct TopChromeState {
    pub window_top: bool,
    pub leading: bool,
    pub captions: bool,
    pub right_phase: panes::PanePhaseKind,
    pub rail: f32,
}

/// Shared handles needed to render the Agent-first outer shell.
pub(super) struct AgentShellHandles<'a> {
    pub chrome: &'a Entity<chrome::WindowChrome>,
    pub panes: &'a Entity<panes::PaneLayout>,
    pub agent_sidebar: &'a Entity<AgentSidebar>,
    pub agent_bench: &'a Entity<AgentBench>,
    pub sidebar: &'a Entity<right_sidebar::RightSidebar>,
    pub bench_top_state: &'a Rc<Cell<TopChromeState>>,
}

/// Installs or clears the Row-1 top-chrome provider on `AgentBench`.
/// Active only in `WorkspaceView::Agent` (never in `Files` view or File Mode).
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
            Some(Rc::new(move |window, cx| {
                let top = top_state.get();
                if !top.window_top {
                    return crate::features::agent_bench::WindowTopChrome::default();
                }
                let leading_el = top
                    .leading
                    .then(|| {
                        chrome_weak
                            .read_with(cx, |c, cx| c.agent_main_leading(top.rail, cx))
                            .ok()
                    })
                    .flatten();
                let trailing_el = chrome_weak
                    .read_with(cx, |c, cx| c.agent_main_trailing(top, window, cx))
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

/// Puppy One's Context-first (`Files`) outer shell:
/// - Start: `ExplorerColumn` (`Explorer` + `SidebarFooter`)
/// - Main: `EditorArea` (or `CloudScreen`) with floating scrim bar
/// - End: `RightSidebar` rendering `FilesRightShell` (`AgentBench` / `Git` / `CloudHistory`)
pub(super) fn render_files_view(
    handles: FilesShellHandles<'_>,
    frame: ViewFrame<'_>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let bar = frame.headerless.then(|| {
        chrome::seam::PaneChrome::new(handles.chrome, handles.panes, frame.panes, frame.rail)
    });
    let mut stack = panes::PaneStack::new();
    if let Some(plane) = frame.plane {
        let visible = frame.panes.start.unwrap_or(plane);
        let column = sidebar::ExplorerColumn::new(handles.explorer.clone())
            .header(bar.map(|b| b.files_sidebar_bar(plane, cx)))
            .footer(handles.footer);
        stack = stack.start(plane, visible, column);
    }
    if !frame.home
        && let Some(visible) = frame.panes.end
    {
        let end = chrome::seam::end_column(
            bar,
            handles.sidebar,
            frame.opening,
            frame.headerless,
            window,
            cx,
        );
        stack = stack.end(frame.layout.auxiliary, visible, end);
    }
    let screen_shown = !frame.home && handles.cloud.read(cx).screen_shown(cx);
    let main = if screen_shown {
        handles.cloud.read(cx).screen.clone().into_any_element()
    } else {
        handles.editor.clone().into_any_element()
    };
    let main = if let Some(b) = bar {
        let front = (!screen_shown).then(|| handles.editor.read(cx).front.clone());
        b.files_main_pane(frame.plane.is_none(), main, front, window, cx)
    } else {
        main
    };
    let main = at(frame.layout.editor)
        .when(frame.home, |d| d.invisible())
        .child(main);
    stack.main(frame.layout.editor, main).into_any_element()
}

/// Puppy Two's Agent-first outer shell (ADE View):
/// - Start: `AgentSidebarColumn` (`AgentSidebar` backed by `Sessions`)
/// - Main: global `AgentBench` (cards & split panes — never covered by `CloudScreen`)
/// - End: `RightSidebar` rendering `ContextDrawer` (`Files | Screen | History`)
///
/// Returns `(element, bench_has_header)`.
pub(super) fn render_agent_view(
    handles: AgentShellHandles<'_>,
    frame: ViewFrame<'_>,
    window: &mut Window,
    cx: &App,
) -> (AnyElement, bool) {
    let bar = frame.headerless.then(|| {
        chrome::seam::PaneChrome::new(handles.chrome, handles.panes, frame.panes, frame.rail)
    });
    let mut stack = panes::PaneStack::new();
    if let Some(plane) = frame.plane {
        let visible = frame.panes.start.unwrap_or(plane);
        let column = AgentSidebarColumn::new(handles.agent_sidebar.clone())
            .header(bar.map(|b| b.agent_sidebar_bar(plane, cx)));
        stack = stack.start(plane, visible, column);
    }
    if !frame.home
        && let Some(visible) = frame.panes.end
    {
        let end = chrome::seam::end_column(
            bar,
            handles.sidebar,
            frame.opening,
            frame.headerless,
            window,
            cx,
        );
        stack = stack.end(frame.layout.auxiliary, visible, end);
    }
    let agent_bench = handles.agent_bench.clone();
    let bench_has_header = agent_bench.read(cx).has_top_header();
    let next_top_state = TopChromeState {
        window_top: frame.headerless,
        leading: frame.plane.is_none(),
        captions: frame.panes.end.is_none(),
        right_phase: frame.panes.end_phase.kind(),
        rail: frame.rail,
    };
    let top_changed = handles.bench_top_state.replace(next_top_state) != next_top_state;
    let main = if top_changed && bench_has_header {
        div().size_full().child(agent_bench).into_any_element()
    } else {
        agent_bench.cached(fill()).into_any_element()
    };
    let main = if let Some(b) = bar {
        b.agent_main_pane(
            frame.plane.is_none(),
            main,
            bench_has_header,
            window,
            cx,
        )
    } else {
        main
    };
    let main = at(frame.layout.editor)
        .when(frame.home, |d| d.invisible())
        .child(main);
    (
        stack.main(frame.layout.editor, main).into_any_element(),
        bench_has_header,
    )
}
