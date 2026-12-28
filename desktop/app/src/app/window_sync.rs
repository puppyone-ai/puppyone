//! Window geometry, editor synchronization and native frame capture.
use super::{editor_area, panes::Layout, panes::PaneLayout};
use crate::{geometry::Rect, theme};
use gpui::*;
use std::path::PathBuf;

impl super::Shell {
    pub(super) fn sync_web_hosts(&self, crossing: bool, window: &mut Window, cx: &App) {
        use crate::web_host::{self, Overlay};
        let overlay = if !self.dialogs.read(cx).is_empty()
            || self.agent.bench.read(cx).dialog_open()
            || self.cloud.read(cx).screen_shown(cx)
            || (self.agent.overview.open() && !self.agent.overview.showing_chat())
            || crossing
        {
            Overlay::All
        } else if self.session.docs.read(cx).loading_remote_pane()
            || (!self.file_mode()
                && self.is_agent_view(cx)
                && !self.right_shows(super::Surface::Preview, cx))
        {
            Overlay::Documents
        } else {
            Overlay::None
        };
        web_host::set_overlay(window, overlay);
        web_host::frame_drawn(window);
    }
}

pub(super) fn constrain_window_to_panes(
    panes: &Entity<PaneLayout>,
    rail: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(minimum) = panes.update(cx, |p, _| p.take_window_minimum(rail)) else {
        return;
    };
    crate::platform::window::set_content_min_size(window, minimum, theme::pane::WINDOW_MIN_HEIGHT);
    let viewport = window.viewport_size();
    if f32::from(viewport.width) < minimum && !window.is_fullscreen() {
        window.resize(size(px(minimum), viewport.height));
    }
}

pub(super) fn sync_editor_area(
    editor: &Entity<editor_area::EditorArea>,
    file_mode: bool,
    start: super::editor_start::StartContext,
    gate: editor_area::EditorGate,
    sync_messages: bool,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |e, cx| {
        if sync_messages {
            e.set_file_mode(file_mode);
        }
        e.set_start_context(start, cx);
        e.set_gate(gate, window, cx);
        if sync_messages {
            e.sync(window, cx);
        }
    });
}

impl super::Shell {
    pub(super) fn capture_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame.captured {
            return;
        }
        #[cfg(feature = "dev-capture")]
        if !self.advance_capture_scenario(window, cx) {
            return cx.notify();
        }
        let Some(path) = std::env::var_os("PUPPYONE_SCREENSHOT") else {
            return;
        };
        self.frame.captured = true;
        if let Err(err) = schedule_screenshot_capture(
            self.frame.layout,
            self.agent.live.displayed_module(),
            #[cfg(feature = "dev-capture")]
            self.agent.overview.open(),
            PathBuf::from(path),
            window,
            cx,
        ) {
            self.show_error(err, cx);
        }
    }
}

fn schedule_screenshot_capture(
    layout: Layout,
    displayed_module: Option<&str>,
    #[cfg(feature = "dev-capture")] overview: bool,
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Geometry {
        framework: &'static str,
        palette: String,
        displayed_module: Option<String>,
        dark: bool,
        header: [f32; 4],
        explorer: [f32; 4],
        footer: [f32; 4],
        editor: [f32; 4],
        auxiliary: [f32; 4],
        #[cfg(feature = "dev-capture")]
        overview: bool,
        #[cfg(feature = "dev-capture")]
        reading: [f32; 4],
        pixels_per_point: f32,
    }
    let rect = |r: Rect| [r.x, r.y, r.w, r.h];
    let geometry = Geometry {
        framework: "GPUI",
        palette: theme::pack_id(),
        displayed_module: displayed_module.map(str::to_owned),
        dark: crate::ui::appearance::ActiveAppearance::is_dark(cx),
        header: rect(layout.header),
        explorer: rect(layout.explorer),
        footer: rect(layout.footer),
        editor: rect(layout.editor),
        auxiliary: rect(layout.auxiliary),
        #[cfg(feature = "dev-capture")]
        overview,
        #[cfg(feature = "dev-capture")]
        reading: [
            theme::conversation_size(),
            theme::conversation_weight().0,
            theme::reply_weight().0,
            theme::ty().left.content,
        ],
        pixels_per_point: window.scale_factor(),
    };
    crate::platform::views::capture::schedule(window, cx, path, &geometry)
        .map_err(|e| e.to_string())
}
