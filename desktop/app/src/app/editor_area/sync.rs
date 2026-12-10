//! Runtime-to-host synchronization, slot host lifecycle, reference refresh,
//! chrome inset propagation, and gate enforcement for `EditorArea`.
use super::{EditorArea, EditorEvent};
use crate::{
    app::Command,
    documents::{ClientMessage, HostMessage},
    file_bench::host::DocumentEditor,
};
use gpui::*;

impl EditorArea {
    /// Updates `chrome_inset` on every open host: top-row panes clear the
    /// floating 40px header while bottom panes in a vertical split stay at 0.
    pub(super) fn sync_chrome_inset(&mut self, cx: &mut Context<Self>) {
        use crate::file_bench::workbench::layout::{Direction, Node};
        fn top_editors<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
            match node {
                Node::Pane { editor, .. } => {
                    if let Some(key) = editor.as_deref() {
                        out.push(key);
                    }
                }
                Node::Split {
                    direction,
                    first,
                    second,
                    ..
                } => {
                    top_editors(first, out);
                    if *direction == Direction::Horizontal {
                        top_editors(second, out);
                    }
                }
            }
        }
        let inset = self.chrome_inset(cx);
        let top_slots: Option<Vec<u64>> = (inset > 0.).then(|| {
            let docs = self.docs.read(cx);
            let Some(state) = docs.state() else {
                return vec![0];
            };
            let mut keys = Vec::new();
            top_editors(&state.layout.root, &mut keys);
            keys.into_iter()
                .filter_map(|k| docs.slot_for_key(k))
                .collect()
        });
        let hosts: Vec<_> = self.hosts.iter().map(|(s, e)| (*s, e.clone())).collect();
        for (slot, editor) in hosts {
            let host_inset = match &top_slots {
                Some(top) if top.contains(&slot) => inset,
                _ => 0.,
            };
            editor.update(cx, |s, cx| s.set_chrome_inset(host_inset, cx));
        }
    }
    /// Refreshes workspace link reference contexts across all open editor hosts (`TODO-48`).
    pub fn refresh_references(&mut self, cx: &mut Context<Self>) {
        let hosts: Vec<_> = self.hosts.iter().map(|(s, e)| (*s, e.clone())).collect();
        for (slot, editor) in hosts {
            let references = self.references(slot, cx);
            let completion = self.completion(slot, cx);
            editor.update(cx, |s, cx| {
                s.set_reference_context(references, cx);
                s.set_completion_context(completion, cx);
            });
        }
        cx.notify();
    }
    /// Hands every open editor the workspace's new backlink index (the
    /// headings and columns `[[Note#` completion offers).
    pub fn refresh_completion(&mut self, cx: &mut Context<Self>) {
        let hosts: Vec<_> = self.hosts.iter().map(|(s, e)| (*s, e.clone())).collect();
        for (slot, editor) in hosts {
            let completion = self.completion(slot, cx);
            editor.update(cx, |s, cx| s.set_completion_context(completion, cx));
        }
        cx.notify();
    }
    /// What link completion offers a document besides its references: the
    /// headings and columns of the other documents of its workspace, from
    /// the workspace's backlink index.
    pub(super) fn completion(
        &self,
        slot: u64,
        cx: &mut App,
    ) -> Option<crate::file_bench::navigation::CompletionContext> {
        if self.file_mode {
            return None;
        }
        let workspace = self.docs.read(cx).slot(slot)?.workspace.clone()?;
        let outlines = self
            .explorer
            .read(cx)
            .backlinks(&workspace)
            .and_then(|state| state.index);
        Some(crate::file_bench::navigation::CompletionContext {
            outlines,
            icon_theme: self.preferences.read(cx).state.file_icon_theme.clone(),
        })
    }
    /// The references a document's links resolve against; a lone file has
    /// no neighbours (`EMPTY_MARKDOWN_WORKSPACE_ENVIRONMENT`).
    pub(super) fn references(
        &self,
        slot: u64,
        cx: &mut App,
    ) -> Option<crate::file_bench::navigation::ReferenceContext> {
        if self.file_mode {
            return None;
        }
        let (workspace, path) = {
            let files = self.docs.read(cx).slot(slot)?;
            let (_, path) = files.opened()?;
            (files.workspace.clone()?, path.to_path_buf())
        };
        self.explorer.update(cx, |session, _| {
            session.reference_context(&workspace, &path)
        })
    }

    /// Hands the runtime each open editor's composition, page history and
    /// view state (where its document is: caret, scroll, cell, page).
    pub(super) fn sample_view_states(&mut self, cx: &mut Context<Self>) {
        let sampled: Vec<(
            u64,
            bool,
            bool,
            Option<crate::file_bench::workbench::view_state::SurfaceViewState>,
        )> = self
            .hosts
            .iter()
            .filter(|(slot, _)| **slot != 0)
            .map(|(slot, editor)| {
                let s = editor.read(cx);
                (
                    *slot,
                    s.composing(cx),
                    s.holds_page_history(cx),
                    s.view_state(cx),
                )
            })
            .collect();
        self.docs.update(cx, |d, _| {
            for (slot, composing, page_history, vs) in sampled {
                d.set_slot_composing(slot, composing);
                d.set_slot_page_history(slot, page_history);
                if let Some(vs) = vs {
                    d.record_view_state(slot, vs);
                }
            }
            d.persist_metadata(false);
        });
    }
    /// Delivers the runtime's messages to the hosts (making a host for a
    /// new slot) and their answers back, drops the hosts of closed slots,
    /// and holds the editors behind the gate.
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sample_view_states(cx);
        // What the active pane shows now joins its project's history, with
        // where the document shown until now was left (just sampled).
        self.docs.update(cx, |d, _| d.track_history());
        let active = self.docs.read(cx).active_slot();
        let mut focus_native = self.hosts.get(&active).is_some_and(|e| e != &self.front);
        for _ in 0..4 {
            let messages = self.docs.update(cx, |d, _| d.take_outgoing());
            if messages.is_empty() {
                break;
            }
            for (slot, message) in messages {
                if !self.hosts.contains_key(&slot) {
                    let editor = self.new_host(slot, window, cx);
                    self.hosts.insert(slot, editor);
                }
                let opened_fresh = matches!(
                    message,
                    HostMessage::Open {
                        external: false,
                        ..
                    } | HostMessage::OpenResource { .. }
                );
                focus_native |= slot == active
                    && matches!(
                        message,
                        HostMessage::Open { .. }
                            | HostMessage::OpenResource { .. }
                            | HostMessage::Oversized { .. }
                    );
                let references = self.references(slot, cx);
                let completion = self.completion(slot, cx);
                let workspace = self
                    .docs
                    .read(cx)
                    .slot(slot)
                    .and_then(|s| s.workspace.clone());
                let replies = self.hosts[&slot].update(cx, |s, cx| {
                    s.set_reference_context(references, cx);
                    s.set_completion_context(completion, cx);
                    s.set_workspace(workspace);
                    s.receive(&message, window, cx)
                });
                if opened_fresh
                    && let Some(saved_vs) = self
                        .docs
                        .update(cx, |d, _| d.take_pending_view_restore(slot))
                {
                    self.hosts[&slot]
                        .update(cx, |s, cx| s.restore_view_state(&saved_vs, window, cx));
                }
                self.docs.update(cx, |d, _| {
                    for reply in replies {
                        d.client_for(slot, reply);
                    }
                });
            }
        }
        // Back / Forward returned to a document whose view is live.
        let restores = self.docs.update(cx, |d, _| d.take_live_view_restores());
        for (slot, view) in restores {
            if let Some(editor) = self.hosts.get(&slot) {
                editor.update(cx, |s, cx| s.restore_view_state(&view, window, cx));
            }
        }
        let retained = self.docs.read(cx).retained_slots();
        let evicted_final: Vec<(
            u64,
            Option<crate::file_bench::workbench::view_state::SurfaceViewState>,
        )> = self
            .hosts
            .iter()
            .filter(|(id, _)| **id != 0 && !retained.contains(id))
            .map(|(id, editor)| (*id, editor.read(cx).view_state(cx)))
            .collect();
        if !evicted_final.is_empty() {
            self.docs.update(cx, |d, _| {
                for (id, vs) in evicted_final {
                    d.set_slot_composing(id, false);
                    d.set_slot_page_history(id, false);
                    if let Some(vs) = vs {
                        d.record_view_state(id, vs);
                    }
                }
            });
        }
        self.hosts.retain(|id, _| retained.contains(id));
        self.tab_focus.retain(|id, _| retained.contains(id));
        if let Some(editor) = self.hosts.get(&active) {
            self.front = editor.clone();
        }
        self.apply_gate(window, cx);
        // `canMovePane`: a handle moves its pane only among others.
        let movable = self
            .docs
            .read(cx)
            .state()
            .is_some_and(|s| s.layout.root.panes().len() > 1);
        for editor in self.hosts.values() {
            editor.update(cx, |e, cx| e.set_pane_movable(movable, cx));
        }
        self.schedule_saved_refresh(cx);
        self.note_saves(cx);
        if self.gate.home || (active == 0 && self.docs.read(cx).state().is_some()) {
            // The editor gives up the keyboard; a control on screen outside
            // it (a Homepage menu, the Explorer) keeps it.
            if !self.focus_elsewhere(window, cx) {
                self.window_focus.focus(window, cx);
            }
            focus_native = false;
        }
        #[cfg(feature = "dev-capture")]
        if std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
            && std::env::var("PUPPYONE_EDITOR_FOCUS").as_deref() == Ok("0")
        {
            focus_native = false;
        }
        if focus_native && !self.gate.modal && !self.docs.read(cx).busy() {
            self.front
                .update(cx, |editor, cx| editor.focus_document(window, cx));
        }
        cx.notify();
    }
    /// Focus is on screen and outside the editors and their tabs.
    fn focus_elsewhere(&self, window: &Window, cx: &App) -> bool {
        // The focused handle contains itself only while it is rendered.
        window.focused(cx).is_some_and(|focused| {
            focused.contains_focused(window, cx)
                && !self
                    .hosts
                    .values()
                    .any(|editor| editor.read(cx).contains_focus(window, cx))
                && !self
                    .tab_focus
                    .values()
                    .chain(self.split_focus.values())
                    .any(|tab| tab.contains_focused(window, cx))
        })
    }
    /// A host for `slot`: its pane menu answers here, its messages go to
    /// the runtime.
    fn new_host(
        &mut self,
        slot: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentEditor> {
        self.tab_focus.insert(slot, cx.focus_handle());
        let owner = cx.entity_id();
        let file_mode = self.file_mode;
        let editor = cx.new(|cx| {
            let mut editor = DocumentEditor::new(cx);
            editor.workbench = true;
            editor.file_mode = file_mode;
            editor.pane_drag = Some(crate::file_bench::workbench::pane::PaneDrag {
                owner,
                slot,
                pane: None,
                live_bounds: None,
            });
            editor
        });
        cx.subscribe_in(
            &editor,
            window,
            move |s, _, event: &ClientMessage, window, cx| {
                if let ClientMessage::Action { action } = event {
                    if s.docs.read(cx).visible_slots().contains(&slot) && !s.gate.modal {
                        s.focus_slot(slot, cx);
                        let close = action == "close-file";
                        if close {
                            s.docs.update(cx, |d, _| {
                                if let Some(active) = d.state().map(|s| s.layout.active.clone()) {
                                    d.close_pane(&active);
                                }
                            });
                        } else if let Some(command) = Command::from_protocol(action) {
                            cx.emit(EditorEvent::Command(command));
                        }
                        s.sync(window, cx);
                        // The closed pane held the focus (its menu): the
                        // pane that becomes active takes it.
                        if close && s.docs.read(cx).active_slot() != 0 {
                            s.front
                                .update(cx, |editor, cx| editor.focus_document(window, cx));
                        }
                    }
                } else {
                    let normalized = matches!(event, ClientMessage::NormalizeLineEndings { .. });
                    let event = event.clone();
                    s.docs.update(cx, |d, _| d.client_for(slot, event));
                    if normalized {
                        s.sync(window, cx);
                        cx.emit(EditorEvent::Pump);
                    }
                }
                cx.notify();
            },
        )
        .detach();
        if file_mode {
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        }
        editor
    }
    /// Holds each editor behind the gate: a dialog, the Homepage, a slot
    /// out of sight, or a document still on its way.
    pub(super) fn apply_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_chrome_inset(cx);
        let visible = self.docs.read(cx).visible_slots();
        let read_only = self.read_only(cx);
        let gate = self.gate;
        let hosts: Vec<_> = self.hosts.iter().map(|(s, e)| (*s, e.clone())).collect();
        for (slot, editor) in hosts {
            let references = self.references(slot, cx);
            let completion = self.completion(slot, cx);
            let blocked = gate.modal
                || gate.home
                || !visible.contains(&slot)
                || self
                    .docs
                    .read(cx)
                    .slot(slot)
                    .is_none_or(|f| f.busy() || f.allow_quit);
            let docs = self.docs.read(cx);
            let loading = docs
                .slot(slot)
                .is_some_and(|f| f.busy() && f.opened().is_none());
            let failure = docs.read_failure(slot);
            editor.update(cx, |s, cx| {
                s.set_reference_context(references, cx);
                s.set_completion_context(completion, cx);
                s.read_only = read_only;
                s.set_reading(loading, failure, cx);
                s.gate(blocked, gate.dark, window, cx);
            });
        }
    }
}
