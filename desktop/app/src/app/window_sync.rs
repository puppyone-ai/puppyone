//! Stateless window synchronization helpers extracted from `Shell` to keep
//! `src/app/mod.rs` within the 800-line composition root budget.
use super::{editor_area, panes::Layout, panes::PaneLayout};
use crate::{geometry::Rect, theme};
use gpui::*;
use std::path::PathBuf;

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

pub(super) fn schedule_screenshot_capture(
    layout: Layout,
    displayed_module: Option<&str>,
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
        pixels_per_point: window.scale_factor(),
    };
    crate::capture::schedule(window, cx, path, &geometry).map_err(|e| e.to_string())
}
