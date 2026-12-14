//! Markdown block-drag add-on (`TA-60`, `TODO-27`, `TODO-88`, `R8`
//! `ADDON_CORE_PORTS`):
//! - Mounted as a [`ViewPlugin`] from `src/editor/markdown/extension.rs` so
//!   `src/editor/view/` contains zero Markdown block-drag state or logic.
//! - Imports ONLY narrow core ports (`core::commands::block_move`,
//!   `core::syntax::block_boundaries`).
//! - Split into [`controller`], [`geometry`], [`overlay`], and [`preview`].
mod controller;
mod geometry;
mod overlay;
mod preview;

use crate::file_bench::{
    viewers::markdown::core::{commands::block_move::Movable, syntax::block_boundaries::BoundaryProvider},
    engines::text::state::{Applied, EditorState},
    engines::view::{
        EditorView, SelectDocEnd, SelectDocStart,
        plugins::{PluginDropOutcome, PluginPointerCx, PluginPointerOutcome, ViewPlugin},
    },
};
use controller::BlockDragController;
use gpui::{prelude::*, *};
use std::any::Any;

actions!(markdown_block_drag, [MoveBlockUp, MoveBlockDown]);

pub const KEY_CONTEXT: &str = "MarkdownBlockDrag";

pub struct BlockDragAddon {
    controller: BlockDragController,
}

impl BlockDragAddon {
    pub fn new(provider: BoundaryProvider) -> Self {
        Self {
            controller: BlockDragController::new(provider),
        }
    }

    pub fn install(provider: BoundaryProvider) -> Box<dyn ViewPlugin> {
        Box::new(Self::new(provider))
    }

    pub(super) fn begin_pointer_drag(&mut self, source: Movable) {
        self.controller.begin_pointer_drag(source);
    }

    #[cfg(test)]
    pub fn is_dragging(&self) -> bool {
        self.controller.is_dragging()
    }

    #[cfg(test)]
    pub fn begin_drag_for_tests(
        &mut self,
        doc: &crate::file_bench::engines::text::buffer::Buffer,
        revision: u64,
        offset: usize,
        boundary: usize,
    ) -> bool {
        self.controller
            .begin_drag_for_tests(doc, revision, offset, boundary)
    }

    #[cfg(test)]
    pub fn finish_drag_for_tests(
        &mut self,
        state: &EditorState,
        read_only: bool,
    ) -> Option<crate::file_bench::engines::text::state::Transaction> {
        self.controller.finish_drag_for_tests(state, read_only)
    }
}

impl ViewPlugin for BlockDragAddon {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn key_context(&self) -> Option<&'static str> {
        Some(KEY_CONTEXT)
    }

    fn register_keymap(&self, cx: &mut App) {
        let c = Some(KEY_CONTEXT);
        cx.bind_keys([
            KeyBinding::new("secondary-shift-up", MoveBlockUp, c),
            KeyBinding::new("secondary-shift-down", MoveBlockDown, c),
        ]);
    }

    fn bind_actions(&self, root: Div, cx: &mut Context<EditorView>) -> Div {
        root.on_action(cx.listener(|view, _: &MoveBlockUp, window, cx| {
            let read_only = view.read_only();
            let state = view.state().clone();
            let tr = view
                .plugin_mut::<BlockDragAddon>()
                .and_then(|addon| addon.controller.move_keyboard(&state, read_only, true));
            if let Some(tr) = tr {
                view.dispatch(tr, cx);
            } else {
                window.dispatch_action(Box::new(SelectDocStart), cx);
            }
        }))
        .on_action(cx.listener(|view, _: &MoveBlockDown, window, cx| {
            let read_only = view.read_only();
            let state = view.state().clone();
            let tr = view
                .plugin_mut::<BlockDragAddon>()
                .and_then(|addon| addon.controller.move_keyboard(&state, read_only, false));
            if let Some(tr) = tr {
                view.dispatch(tr, cx);
            } else {
                window.dispatch_action(Box::new(SelectDocEnd), cx);
            }
        }))
    }

    fn on_applied(&mut self, applied: &Applied, _state: &EditorState) {
        self.controller.on_applied(applied);
    }

    fn on_blur(&mut self, _state: &EditorState) -> bool {
        self.controller.on_blur()
    }

    fn on_escape(&mut self, _state: &EditorState) -> bool {
        self.controller.on_escape()
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        ctx: &mut PluginPointerCx,
    ) -> PluginPointerOutcome {
        self.controller.on_mouse_move(event, ctx)
    }

    fn on_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        ctx: &mut PluginPointerCx,
    ) -> Option<PluginDropOutcome> {
        self.controller.on_mouse_up(event, ctx)
    }

    fn overlay(&self, view: &EditorView, cx: &mut Context<EditorView>) -> Vec<AnyElement> {
        overlay::build_overlay(
            self.controller.hover.as_ref(),
            self.controller.dragging.as_ref(),
            view,
            cx,
        )
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/addons/block_drag/mod.rs"]
mod unit_tests;
