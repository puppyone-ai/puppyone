//! Recompute a native view only when its input changes. Legacy workers are test fixtures.
use super::{
    Shell,
    active_context::WorkspaceTarget,
    agent_bench::AgentCore,
    sessions::{Mark, Sessions},
    views::ViewFrame,
};
use crate::features::ui_templates::{self, ActionHandler, Skin};
#[cfg(test)]
use crate::features::ui_templates::{Program, template_worker};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
#[cfg(test)]
use po_ui_templates::live;
use po_ui_templates::ui::{self, Input, Scene, SessionId, State};
use std::{rc::Rc, sync::Arc};

#[derive(Default)]
pub(super) struct Live {
    #[cfg(test)]
    pending: Option<(Arc<Program>, Input)>,
    native: Option<(Arc<Skin>, Input)>,
    binding: Option<u64>,
    scope: Option<WorkspaceTarget>,
    // Only guest toggle bits are retained. Never cache an actionable scene.
    toggles: Vec<(WorkspaceTarget, u64)>,
    generation: u64,
    #[cfg(test)]
    running: bool,
    local: u64,
    // Unlike machine toggles, these are owned by the current window and appearance.
    window_owner: Option<&'static str>,
    window_local: u64,
    window_panels: crate::features::template_panel::WindowPanels,
    displayed: u64,
    last: Option<Arc<Scene>>,
    applied: Option<Arc<Skin>>,
    #[cfg(test)]
    custom: Option<ui::Root>,
}
pub(super) struct Frame {
    pub scene: Arc<Scene>,
    pub open: ActionHandler,
    pub accent: Rgba,
    pub standard: bool,
    pub native: Option<po_ui_templates::native::Root>,
    pub owner: Option<&'static str>,
    pub panels: std::collections::BTreeMap<String, AnyElement>,
}
impl Frame {
    // The same native resizable pane fast path is available to every author.
    // Custom ordering, extra children and decorated roots go through draw_scene.
    fn bind(scene: Arc<Scene>, open: ActionHandler, input: &Input) -> Self {
        let root = &scene.root;
        let mut columns = root.children.iter();
        // The native stack owns the saved widths. Only its exact mount
        // sequence is eligible. Never discard a user's extra paint or action.
        let standard = root.kind == ui::Kind::Row
            && root.action.is_none()
            && root.style == ui::row().size_full().bg(input.canvas).style
            && (!input.sidebar
                || columns.next().is_some_and(|node| {
                    [
                        ui::official::panes::DEFAULT_AGENT_WIDTH,
                        ui::official::panes::DEFAULT_EXPLORER_WIDTH,
                    ]
                    .into_iter()
                    .any(|width| node == &ui::Kind::Sidebar.view().resizable(width))
                }))
            && columns.next() == Some(&ui::Kind::Workbench.view().flex_1())
            && (!input.drawer
                || columns.next().is_some_and(|node| {
                    [
                        ui::official::panes::DEFAULT_ADE_DRAWER_WIDTH,
                        ui::official::panes::DEFAULT_RIGHT_SIDEBAR_WIDTH,
                    ]
                    .into_iter()
                    .any(|width| node == &ui::Kind::Drawer.view().resizable(width))
                }))
            && columns.next().is_none();
        Self {
            scene,
            open,
            accent: crate::theme::template_color(input.accent),
            standard,
            native: None,
            owner: None,
            panels: Default::default(),
        }
    }
    fn official(input: &Input) -> Self {
        Self::bind(
            Arc::new(Scene::render(input, Default::default())),
            Rc::new(|_, _, _| {}),
            input,
        )
    }
}
impl Live {
    pub(super) fn displayed_module(&self) -> Option<&str> {
        if self.displayed != self.generation || self.last.is_none() {
            return None;
        }
        #[cfg(test)]
        if self.native.is_none() {
            if self.running {
                return None;
            }
            return Some(&self.applied.as_ref()?.program.as_ref()?.digest);
        }
        Some(self.native.as_ref()?.0.native?.id)
    }

    pub(super) fn clear_toggles(&mut self) {
        self.binding = None;
        self.local = 0;
        self.scope = None;
        self.toggles.clear();
    }

    fn bind_scope(&mut self, target: Option<&WorkspaceTarget>) {
        if self.scope.as_ref() == target {
            return;
        }
        if let Some(previous) = self.scope.take()
            && self.local != 0
        {
            self.toggles.push((previous, self.local));
        }
        self.local = self
            .toggles
            .iter()
            .position(|(key, _)| Some(key) == target)
            .map(|index| self.toggles.swap_remove(index).1)
            .unwrap_or(0);
        self.scope = target.cloned();
    }
    #[cfg(test)]
    pub(super) fn override_for_test(&mut self, root: Option<ui::Root>) {
        self.custom = root;
    }
}

pub(super) fn opaque(window: u64, card: &str) -> SessionId {
    let mut h = blake3::Hasher::new();
    h.update(&window.to_le_bytes());
    h.update(card.as_bytes());
    SessionId(u64::from_le_bytes(
        h.finalize().as_bytes()[..8].try_into().unwrap(),
    ))
}
fn packed(c: Rgba) -> u32 {
    u32::from_be_bytes([c.r, c.g, c.b, c.a].map(|f| (f * 255.).round() as u8))
}
fn project(s: &Sessions, w: u64, data: &mut Input) {
    let lib = s.library();
    // Library cards are stored by place, not necessarily in the visible Space order.
    let order: std::collections::HashMap<_, _> = lib
        .spaces
        .iter()
        .enumerate()
        .map(|(i, g)| (g.id.as_str(), (i, g.name.as_str())))
        .collect();
    let mut ranks = std::collections::HashMap::new();
    const LIMIT: usize = 160;
    for card in lib
        .cards
        .iter()
        .filter(|c| s.matches_scope(c) && s.listed(c))
    {
        // Reserve the last slot for the selected card if it lies beyond the cap.
        if data.sessions.len() == LIMIT {
            if data.active.is_some() || s.shown().is_none() {
                break;
            }
            if s.shown() != Some(card.id.as_str()) {
                continue;
            }
            data.sessions.pop();
        }
        let id = opaque(w, &card.id);
        if s.shown() == Some(card.id.as_str()) {
            data.active = Some(id);
        }
        let (rank, group) = card
            .space
            .as_deref()
            .and_then(|id| order.get(id).copied())
            .unwrap_or((usize::MAX, "Chats"));
        ranks.insert(id, rank);
        let state = match s.card_mark(card) {
            Some(Mark::Running) => State::Running,
            Some(Mark::Waiting) => State::Waiting,
            Some(Mark::Unread) => State::Unread,
            _ => State::Idle,
        };
        data.sessions.push(ui::Session::new(
            id.0,
            card.title().unwrap_or("…"),
            group,
            state,
        ));
    }
    data.sessions.sort_by_key(|card| ranks[&card.id()]);
}
impl AgentCore {
    pub(super) fn live_enabled(&self) -> bool {
        #[cfg(test)]
        if self.live.pending.is_some() {
            return true;
        }
        self.live.native.is_some()
    }
    #[cfg(test)]
    fn request_scene(&mut self, program: &Arc<Program>, input: &Input, cx: &mut Context<Shell>) {
        let state = &mut self.live;
        let changed = state
            .pending
            .as_ref()
            .is_none_or(|(p, i)| !Arc::ptr_eq(p, program) || i != input);
        if changed {
            state.generation = state.generation.wrapping_add(1);
            state.pending = Some((program.clone(), input.clone()));
        } else {
            return;
        }
        if state.running {
            return;
        }
        self.start_scene(cx);
    }
    #[cfg(test)]
    fn start_scene(&mut self, cx: &mut Context<Shell>) {
        let state = &mut self.live;
        let Some((program, input)) = state.pending.clone() else {
            return;
        };
        let generation = state.generation;
        state.running = true;
        let request = cx
            .background_executor()
            .spawn(async move { live::evaluate(template_worker()?, &program.module, &input) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |shell, cx| {
                let live = &mut shell.agent.live;
                live.running = false;
                if generation != live.generation {
                    shell.agent.start_scene(cx);
                    return;
                }
                match result {
                    Ok(frame) => {
                        if live.last.as_ref().is_none_or(|old| {
                            old.chat != frame.chat
                                || old.turn != frame.turn
                                || old.theme != frame.theme
                        }) {
                            live.applied = None;
                        }
                        live.last = Some(Arc::new(frame));
                        live.displayed = generation;
                        ui_templates::global(cx).update(cx, |s, cx| s.view_failure(None, cx));
                    }
                    Err(message) => {
                        po_platform::diagnosticln!("Agent template update rejected: {message}");
                        ui_templates::global(cx)
                            .update(cx, |s, cx| s.view_failure(Some(message), cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn template_frame(
        &mut self,
        selected: Option<&str>,
        frame: &ViewFrame<'_>,
        window: &Window,
        cx: &mut Context<Shell>,
    ) -> Frame {
        let store = ui_templates::global(cx);
        let skin = store.read(cx).skin(selected);
        let owner = skin.native.map(|n| n.id);
        if self.live.window_owner != owner {
            self.live.window_owner = owner;
            self.live.window_local = 0;
            self.live.window_panels = Default::default();
        }
        let win = window.window_handle().window_id().as_u64();
        let t = cx.palette();
        let mut input = Input {
            // Breakpoints describe the usable stage. An omitted native drawer
            // still owns the trailing area, even on a custom root.
            width: (frame.w - frame.panes.end.map_or(0., |_| frame.layout.auxiliary.w)).max(0.)
                as u16,
            height: (frame.h
                - if frame.headerless {
                    0.
                } else {
                    crate::theme::HEADER
                })
            .max(0.) as u16,
            sidebar: frame.plane.is_some(),
            drawer: frame.panes.end.is_some(),
            dark: cx.is_dark(),
            canvas: packed(t.agent()),
            accent: packed(t.accent),
            ..Default::default()
        };
        #[cfg(test)]
        let custom = self.live.custom;
        #[cfg(not(test))]
        let custom: Option<ui::Root> = None;
        if self
            .live
            .native
            .as_ref()
            .is_some_and(|(prev, _)| !Arc::ptr_eq(prev, &skin))
        {
            self.live.native = None;
            self.live.applied = None;
            self.live.clear_toggles();
            self.live.last = None;
            self.live.generation = self.live.generation.wrapping_add(1);
            self.bench.update(cx, |b, cx| b.use_skin(skin.clone(), cx));
        }
        if !skin.has_live_view() && custom.is_none() {
            let live = &mut self.live;
            let changed = live.last.take().is_some();
            #[cfg(test)]
            let changed = live.pending.take().is_some() || changed;
            if changed {
                live.generation = live.generation.wrapping_add(1);
                live.applied = None;
                live.clear_toggles();
                store.update(cx, |s, cx| s.view_failure(None, cx));
                self.bench.update(cx, |b, cx| b.use_skin(skin, cx));
            }
            return Frame::official(&input);
        }
        #[cfg(test)]
        if let Some((old, _)) = &self.live.pending
            && skin
                .program
                .as_ref()
                .is_some_and(|p| p.digest != old.digest)
        {
            self.live.clear_toggles();
        }
        let sessions = self.sessions.read(cx);
        let binding = sessions.context().generation();
        let live = &mut self.live;
        if live.binding != Some(binding) {
            // A pending or failed render must not display a previous computer's cards.
            live.binding = Some(binding);
            live.generation = live.generation.wrapping_add(1);
            #[cfg(test)]
            {
                live.pending = None;
            }
            live.last = None;
            live.applied = None;
            live.native = None;
            live.bind_scope(sessions.context().workspace());
            self.bench.update(cx, |b, cx| b.use_skin(skin.clone(), cx));
        }
        input.local = live.local;
        input.window_local = live.window_local;
        let resolved = crate::theme::resolved(input.dark);
        input.colors =
            ui::Colors::from_fn(|key| resolved.style.get(key).expect("shared style role").packed());
        let sessions = self.sessions.read(cx);
        if sessions.chat_visible(cx) {
            project(sessions, win, &mut input);
        }
        if let Some(native) = skin.native {
            if live.native.as_ref().is_none_or(|(_, prev)| *prev != input) {
                let scene = Scene::render(&input, native.views);
                if let Err(error) =
                    scene.validate_with_panels(&input, |name| skin.panels.contains_key(name))
                {
                    if ui_templates::developer_mode() {
                        ui_templates::reject_developer_style(&error);
                    }
                    store.update(cx, |s, cx| s.view_failure(Some(error), cx));
                    return Frame::official(&input);
                }
                live.generation = live.generation.wrapping_add(1);
                live.displayed = live.generation;
                if live.last.as_ref().is_none_or(|old| {
                    old.chat != scene.chat || old.turn != scene.turn || old.theme != scene.theme
                }) {
                    live.applied = None;
                }
                live.native = Some((skin.clone(), input.clone()));
                live.last = Some(Arc::new(scene));
            }
        } else if let Some(root) = custom {
            let scene = Scene::render(
                &input,
                ui::Overrides {
                    root,
                    ..Default::default()
                },
            );
            if scene.validate(&input).is_err() {
                return Frame::official(&input);
            }
            self.live.displayed = self.live.generation;
            self.live.last = Some(Arc::new(scene));
        }
        #[cfg(test)]
        if skin.native.is_none()
            && custom.is_none()
            && let Some(p) = &skin.program
        {
            self.request_scene(p, &input, cx);
        }
        let live = &mut self.live;
        let Some(scene) = live.last.clone() else {
            return Frame::official(&input);
        };
        if live.displayed == live.generation
            && live
                .applied
                .as_ref()
                .is_none_or(|last| !Arc::ptr_eq(last, &skin))
            && custom.is_none()
        {
            let mut next = (*skin).clone();
            next.scene = Some(scene.clone());
            self.bench
                .update(cx, |b, cx| b.use_skin(Arc::new(next), cx));
            live.applied = Some(skin.clone());
        }
        let generation = live.displayed;
        let shell = cx.entity().downgrade();
        let open: ActionHandler = Rc::new(move |action, w, cx| {
            if w.window_handle().window_id().as_u64() != win {
                return;
            }
            let Some(shell) = shell.upgrade() else {
                return;
            };
            let state = shell.read(cx);
            if state.agent.live.generation != generation
                || !state.is_agent_view(cx)
                || !state.active_context(cx).is_current(binding)
            {
                return;
            }
            let id = match action {
                ui::Action::Toggle(bit) | ui::Action::WindowToggle(bit) => {
                    if bit < 64 {
                        shell.update(cx, |s, cx| {
                            let live = &mut s.agent.live;
                            if matches!(action, ui::Action::WindowToggle(_)) {
                                live.window_local ^= 1u64 << bit;
                            } else {
                                live.local ^= 1u64 << bit;
                            }
                            cx.notify();
                        });
                    }
                    return;
                }
                ui::Action::OpenChat(id) => id,
            };
            let sessions = state.agent.sessions.clone();
            let s = sessions.read(cx);
            if !s.chat_visible(cx) {
                return;
            }
            let Some(card) = s
                .library()
                .cards
                .iter()
                .find(|c| s.matches_scope(c) && s.listed(c) && opaque(win, &c.id) == id)
                .map(|c| c.id.clone())
            else {
                return;
            };
            sessions.update(cx, |s, cx| s.show_card(&card, None, w, cx));
        });
        let mut frame = Frame::bind(scene, open, &input);
        frame.owner = owner;
        frame.native = skin.native.and_then(|entry| entry.root);
        frame.standard &= frame.native.is_none();
        if let Some(package) = owner
            && !frame.standard
            && !skin.panels.is_empty()
        {
            let sessions = self.sessions.downgrade();
            frame.panels = live.window_panels.mounts(
                package,
                skin.panels.keys(),
                &input,
                Rc::new(move |window, cx| {
                    let _ = sessions.update(cx, |s, cx| {
                        s.new_session_on(s.active_machine(), None, window, cx);
                    });
                }),
            );
        }
        frame
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/template_view.rs"]
mod unit_tests;
