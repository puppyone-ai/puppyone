//! Puppy Two's left sidebar, laid out like a terminal's session list: each
//! computer (This Mac, then each Cloud Machine) heads its Spaces — groups
//! the user makes, names and fills — and its loose cards. A computer is set
//! as a quiet heading and the cards as the rows, so the cards lead: the
//! computer in use opens, the others fold to their heading and the most
//! pressing mark among their cards. A card is a workspace: clicked, it shows its
//! sessions side by side on the right, each under a name bar. Cards are
//! dragged to rearrange them, filed into a Space or taken out of it, dropped
//! on the panes to bring their sessions in, or deleted directly from the list;
//! a pane's name bar is dragged to rearrange the card's sessions, onto
//! another card to move it there, or onto the sidebar to give it a card of
//! its own. The folder a session works in is the session's own fact, never what
//! groups it.
//!
//! The sidebar only draws: what it lists and how each session stands come
//! from the [`Sessions`] store, and what the user does here goes to the
//! store as a command. Menus and names being edited are its own.
use super::agent_bench::CloudConnectionState;
use super::fill;
use super::sessions::{Card, CardPlacement, Machine, Mark, PaneDrop, Place, Sessions, Space};
use super::user_account::{self, UserAccountState};
use crate::{
    features::{
        agent_bench::{CardDrag, Id, PaneDrag},
        cloud::{CatalogState, CloudCatalog},
        settings::{Page, PreferencesStore},
    },
    localization::{Arg, t as tr, tf},
    theme::{self, Theme, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            AnchoredMenu, Button, ButtonVariant, ComputerIdentity, ComputerMark, Dialog, Icon,
            Menu, MenuItem, MenuVariant, PersonMark, PopoverMenu, ProductIcon, RowActionButton,
            RowVariant, SidebarRow, SidebarStatusKind, SidebarStatusMark, Spinner, tooltip,
        },
        form_input::{InputEvent, TextInput},
    },
    workspace::cloud::{
        catalog::CloudEntry,
        machines::{mark_initial, mark_tone},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Selectable as _, h_flex, v_flex},
    component::Sizable as _,
};
use std::collections::HashMap;

mod card_mark;
mod customize;
mod drag;
mod layout;
mod list;
mod motion;

/// Which computer resource surface to open when inspecting a computer from the left sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum InspectComputerSurface {
    Files,
    Screen,
    Settings,
}

/// What Puppy Two's Agent sidebar asks of the window shell.
pub(in crate::app) enum AgentSidebarEvent {
    /// Opens a fresh chat on the active card's computer (or `This Mac` when nothing is selected).
    NewThread,
    /// Opens ADE View's "New cloud machine" sheet (`ade-new-machine/v1.html`).
    NewCloudMachine,
    /// Asks the window to open the permanent delete confirmation dialog for a
    /// Cloud Computer (`project.delete` capability required).
    DeleteCloudMachine { project_id: String, name: String },
    /// Opens a computer directly in the right Context Drawer (`Files`, `Screen`,
    /// or `Settings`). When `new_chat` is `true` (left-clicking a computer row),
    /// also switches the center pane to a fresh blank chat on that computer.
    InspectComputer {
        machine: Machine,
        surface: InspectComputerSurface,
        new_chat: bool,
    },
    /// Opens a hosted Cloud Project from the sidebar (optionally starting a
    /// fresh hosted task once inside).
    #[allow(dead_code)]
    OpenCloudProject { project_id: String, new_chat: bool },
    /// Refreshes a folded Cloud Computer's session list over the lightweight
    /// Control Plane when the user expands its sidebar group (zero sandbox wake).
    SyncCloudSessions(String),
    /// Retries loading the shared Cloud Project catalog after a failure.
    RefreshCloudCatalog,
    /// Opens the shared Sign-In dialog from the sidebar's account footer.
    SignIn,
    /// Opens a Settings page (Account or General) from the sidebar's account menu.
    OpenSettings(Page),
}
impl EventEmitter<AgentSidebarEvent> for AgentSidebar {}

/// A computer heads its chats as an avatar heads a run of messages: its
/// mark is the largest in the list and stands once in a column of its own,
/// and everything the computer holds starts where its name does.
const AVATAR: f32 = 20.;
/// The computer's mark inside its avatar slot: a step under the slot, so a
/// solid silhouette weighs no more than the cards' line marks.
const MACHINE_MARK: f32 = 16.;
/// From a heading's edge to its avatar, and from the avatar to the name.
const AVATAR_INSET: f32 = 2.;
const AVATAR_GAP: f32 = 7.;
/// How far a computer's Spaces and cards sit in, so that their content
/// lines up with the computer's name (rows keep their own content inset).
const BODY_INSET: f32 = AVATAR_INSET + AVATAR + AVATAR_GAP;
/// Horizontal center of the computer's avatar within its block (`17.5px`),
/// matching IDE View's vertical tree guide anchored directly under the
/// parent's leading icon.
const MACHINE_GUIDE_X: f32 = metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET + (AVATAR - 1.) / 2.;
/// Nested indentation of a Space's children under its heading, leaving room
/// for its own vertical guide line.
const SPACE_BODY_INSET: f32 = 14.;
/// Horizontal position of a Space's vertical guide line inside `machine_body`.
const SPACE_GUIDE_X: f32 = metric::SIDEBAR_ROW_CONTENT_LEFT + 4.5;
/// Exact height of a Space or "Chats" sub-heading (`mt(6) + h(26)`).
const SUBHEADING_HEIGHT: f32 = 32.;
/// Exact height of an empty Space's drop placeholder (`h(28)`).
const SPACE_EMPTY_HEIGHT: f32 = 28.;
/// Height of the sidebar search field and no-matches placeholder.
const SEARCH_HEIGHT: f32 = 28.;
/// Small glyphs in headings: the search field's, a loading computer's.
const HEADING_GLYPH: f32 = 16.;
/// A card's mark: its Agent's glyph alone, no tile, a step under the
/// computer's avatar so the computer leads.
const ROW_MARK: f32 = 16.;

/// What a card's, Space's, or Computer's menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum MenuTarget {
    Card(String),
    Space(String),
    LocalMachine,
    CloudMachine(String),
}
struct SidebarMenu {
    target: MenuTarget,
    at: Point<Pixels>,
}

/// Confirmation dialog payload before unlocking a locked private Cloud task
/// to become visible to teammates.
#[derive(Clone, Debug, PartialEq, Eq)]
struct UnlockConfirm {
    project_id: String,
    thread_id: String,
    title: String,
}

/// The name being edited in place.
#[derive(Clone, Debug, PartialEq)]
enum Naming {
    Space(String),
    Card(String),
}

pub(super) struct AgentSidebar {
    sessions: Entity<Sessions>,
    catalog: Entity<CloudCatalog>,
    preferences: Entity<PreferencesStore>,
    /// Cloud Project id currently opening in this window (if any).
    opening_cloud: Option<String>,
    /// Fallback display name for an active hosted Cloud Project not yet in `catalog`.
    active_cloud_name: Option<String>,
    /// Explicit user fold overrides per Cloud Computer id (`true` = folded,
    /// `false` = expanded). Absent entries expand while active/shown and fold otherwise.
    cloud_folded: HashMap<String, bool>,
    /// Whether the user folded This Mac's block.
    local_folded: bool,
    /// Whether the shared bottom Account popover menu is open.
    account_menu_open: bool,
    menu: Option<SidebarMenu>,
    unlock_confirm: Option<UnlockConfirm>,
    customizing: Option<customize::ComputerCustomize>,
    renaming: Option<(Naming, Entity<TextInput>)>,
    /// Virtualized list scroll state (renders only visible rows; clamps scroll
    /// offsets immediately in its wheel handler so top sticky headers never flicker).
    list_state: ListState,
    /// Cached flat row layout rebuilt only when sidebar data, folds, search,
    /// density, or disclosure motion changes — never while scrolling.
    layout: layout::SidebarLayout,
    layout_dirty: bool,
    /// The search over the list (⌘K; hidden until invoked).
    search: Entity<TextInput>,
    search_open: bool,
    /// Live spatial rearrangement and Apple-style spring-load state while a
    /// `CardDrag` or `PaneDrag` moves across the sidebar.
    drag: drag::SidebarDragState,
    /// Cancellable dwell + double-pulse timer for spring-loading a card on hover.
    spring_task: Option<Task<()>>,
    /// Disclosure animations for computers and Spaces (mirrors IDE View's
    /// Explorer motion).
    motion: motion::SidebarMotion,
    /// Newly arrived Cloud Machine playing the 1.6s arrival glow (`ade-new-machine/v1.html`).
    arrived_machine: Option<(String, std::time::Instant)>,
    /// Dev captures (`cloud-fixture`): Cloud Machines listed without an
    /// account, and the one in use.
    #[cfg(feature = "dev-capture")]
    lab_cloud: Option<(Vec<CloudEntry>, String)>,
}

impl AgentSidebar {
    pub fn new(
        sessions: Entity<Sessions>,
        catalog: Entity<CloudCatalog>,
        preferences: Entity<PreferencesStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&sessions, |s, _, cx| s.mark_dirty(cx)).detach();
        cx.observe(&catalog, |s, _, cx| s.mark_dirty(cx)).detach();
        cx.observe(&preferences, |s, _, cx| {
            s.ensure_cloud_loaded(cx);
            s.mark_dirty(cx);
        })
        .detach();
        let cloud_machines = crate::features::cloud::global_machines(cx);
        cx.observe(&cloud_machines, |s, _, cx| s.mark_dirty(cx))
            .detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| {
            if !matches!(user_account::state(cx), UserAccountState::SignedIn { .. }) {
                s.account_menu_open = false;
            } else {
                s.ensure_cloud_loaded(cx);
            }
            s.mark_dirty(cx);
        })
        .detach();
        let sidebar = Self {
            sessions,
            catalog,
            preferences,
            opening_cloud: None,
            active_cloud_name: None,
            cloud_folded: HashMap::new(),
            local_folded: false,
            account_menu_open: false,
            menu: None,
            unlock_confirm: None,
            customizing: None,
            renaming: None,
            list_state: ListState::new(0, ListAlignment::Top, px(200.)),
            layout: layout::SidebarLayout::default(),
            layout_dirty: true,
            search: Self::search_input(window, cx),
            search_open: false,
            drag: drag::SidebarDragState::default(),
            spring_task: None,
            motion: motion::SidebarMotion::default(),
            arrived_machine: None,
            #[cfg(feature = "dev-capture")]
            lab_cloud: None,
        };
        sidebar.ensure_cloud_loaded(cx);
        sidebar
    }

    pub(super) fn mark_dirty(&mut self, cx: &mut Context<Self>) {
        self.layout_dirty = true;
        cx.notify();
    }

    /// Highlights a newly turned-on Cloud Machine heading with a 1.6s arrival
    /// glow (`ade-new-machine/v1.html` `.mh.new`) and expands its group.
    pub(in crate::app) fn flash_new_machine(&mut self, project_id: String, cx: &mut Context<Self>) {
        self.cloud_folded.insert(project_id.clone(), false);
        self.arrived_machine = Some((project_id, std::time::Instant::now()));
        self.mark_dirty(cx);
    }

    /// Current opacity (`0.14 -> 0.0` over 1.6s) of the arrival highlight for `project_id`.
    pub(super) fn arrival_alpha(&self, project_id: &str) -> f32 {
        let Some((id, started)) = &self.arrived_machine else {
            return 0.;
        };
        if id != project_id {
            return 0.;
        }
        let elapsed = started.elapsed().as_secs_f32();
        if elapsed >= 1.6 {
            0.
        } else {
            let t = (elapsed / 1.6).clamp(0., 1.);
            0.14 * (1. - t) * (1. - t)
        }
    }

    fn ensure_cloud_loaded(&self, cx: &mut App) {
        let enabled = crate::features::flags::cloud_enabled(&self.preferences, cx);
        if !enabled || !matches!(user_account::state(cx), UserAccountState::SignedIn { .. }) {
            return;
        }
        self.catalog.update(cx, |c, cx| c.ensure(true, false, cx));
        crate::features::cloud::global_machines(cx)
            .update(cx, |m, cx| m.ensure(true, true, false, cx));
    }

    /// Updates the sidebar's view of any Cloud Project currently opening or
    /// active in this window so loading spinners and fallback titles stay live.
    pub fn set_cloud_context(
        &mut self,
        opening_cloud: Option<String>,
        active_cloud_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.opening_cloud != opening_cloud || self.active_cloud_name != active_cloud_name {
            self.opening_cloud = opening_cloud;
            self.active_cloud_name = active_cloud_name;
            self.mark_dirty(cx);
        }
    }

    // ------------------------------------------------------------ commands

    fn show_card(
        &mut self,
        id: &str,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.sessions
            .update(cx, |s, cx| s.show_card(id, focus, window, cx));
    }

    fn new_session(&mut self, space: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let machine = space
            .as_deref()
            .and_then(|id| self.sessions.read(cx).library().space(id))
            .map(|sp| sp.machine.clone())
            .unwrap_or(Machine::Local);
        self.sessions
            .update(cx, |s, cx| s.new_session_on(machine, space, window, cx));
    }

    fn drop_pane(
        &mut self,
        tab: Id,
        target: PaneDrop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_drag_immediate();
        self.sessions.update(cx, |s, cx| {
            s.drop_pane(tab, target, window, cx);
        });
    }

    fn move_card(&mut self, id: &str, place: Place, before: Option<&str>, cx: &mut Context<Self>) {
        self.clear_drag_immediate();
        self.sessions
            .update(cx, |s, cx| s.move_card(id, place, before, cx));
    }

    fn move_card_at(
        &mut self,
        id: &str,
        place: Place,
        placement: CardPlacement,
        cx: &mut Context<Self>,
    ) {
        self.clear_drag_immediate();
        self.sessions
            .update(cx, |s, cx| s.move_card_at(id, place, placement, cx));
    }

    fn clear_drag_immediate(&mut self) {
        self.drag.active = None;
        self.drag.target = None;
        self.drag.spring = None;
        self.spring_task = None;
        self.drag.slides.reset_immediate();
    }

    fn clear_drag_hover(&mut self, cx: &mut Context<Self>) {
        let changed = self.drag.active.is_some()
            || self.drag.target.is_some()
            || self.drag.spring.is_some();
        self.drag.active = None;
        self.drag.target = None;
        self.drag.spring = None;
        self.spring_task = None;
        if changed {
            cx.notify();
        }
    }

    fn pointer_list_y(&self, frame_bounds: Bounds<Pixels>, position: Point<Pixels>) -> f32 {
        let top = self.list_state.logical_scroll_top();
        let scroll_y = match self.layout.rows.get(top.item_ix) {
            Some(row) => row.top + f32::from(top.offset_in_item),
            None => self.layout.total_height,
        };
        scroll_y + (f32::from(position.y) - f32::from(frame_bounds.origin.y))
    }

    fn on_card_drag_move(
        &mut self,
        drag_card_id: &str,
        frame_bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !frame_bounds.contains(&position) {
            self.clear_drag_hover(cx);
            return;
        }
        let Some(machine) = self
            .sessions
            .read(cx)
            .library()
            .card(drag_card_id)
            .map(|c| c.machine.clone())
        else {
            self.clear_drag_hover(cx);
            return;
        };
        let list_y = self.pointer_list_y(frame_bounds, position);
        let vacate_row_ix = drag::card_row_index(&self.layout, drag_card_id);
        let next_active = Some(drag::ActiveDragKind::Card {
            card_id: drag_card_id.to_owned(),
            machine: machine.clone(),
            vacate_row_ix,
        });
        let next_target = drag::resolve_card_drag(&self.layout, drag_card_id, &machine, list_y);
        if self.drag.active != next_active || self.drag.target != next_target {
            self.drag.active = next_active;
            self.drag.target = next_target;
            self.drag.spring = None;
            self.spring_task = None;
            cx.notify();
        }
    }

    fn on_pane_drag_move(
        &mut self,
        drag_tab: Id,
        frame_bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !frame_bounds.contains(&position) {
            self.clear_drag_hover(cx);
            return;
        }
        let Some(source) = self.sessions.read(cx).pane_drag_source(drag_tab) else {
            self.clear_drag_hover(cx);
            return;
        };
        let list_y = self.pointer_list_y(frame_bounds, position);
        let open_gap = self.drag.open_additive_gap(self.layout.row_stride);
        let next_target = {
            let sessions = self.sessions.read(cx);
            let library = sessions.library();
            drag::resolve_pane_drag(
                &self.layout,
                &source,
                self.drag.target.as_ref(),
                open_gap,
                |card_id| library.card(card_id).is_some_and(drag::card_can_combine),
                list_y,
            )
        };
        let vacate_row_ix = (!source.shared)
            .then(|| drag::card_row_index(&self.layout, &source.card_id))
            .flatten();
        let next_active = Some(drag::ActiveDragKind::Pane {
            source,
            vacate_row_ix,
        });
        let spring_target = match &next_target {
            Some(drag::DragTarget::SpringCard { card_id, .. }) => Some(card_id.clone()),
            _ => None,
        };
        let changed = self.drag.active != next_active || self.drag.target != next_target;
        self.drag.active = next_active;
        self.drag.target = next_target;
        let spring_changed = self.sync_spring_load(spring_target, window, cx);
        if changed || spring_changed {
            cx.notify();
        }
    }

    fn sync_spring_load(
        &mut self,
        target_card: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target_id) = target_card else {
            let had = self.drag.spring.is_some();
            self.drag.spring = None;
            self.spring_task = None;
            return had;
        };
        if self
            .drag
            .spring
            .as_ref()
            .is_some_and(|s| s.card_id == target_id)
        {
            return false;
        }
        if self.sessions.read(cx).shown() == Some(target_id.as_str()) {
            self.drag.spring = Some(drag::SpringState {
                card_id: target_id,
                visual: drag::SpringVisual::Fired,
            });
            self.spring_task = None;
            return true;
        }
        self.drag.spring = Some(drag::SpringState {
            card_id: target_id.clone(),
            visual: drag::SpringVisual::Hover,
        });
        let reduce_motion = cx.reduce_motion();
        let task = cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(drag::SPRING_DWELL).await;
            if reduce_motion {
                executor.timer(drag::SPRING_DWELL).await;
            } else {
                for &(phase, dur) in &[
                    (drag::SpringVisual::PulseOn, drag::SPRING_PULSE_ON),
                    (drag::SpringVisual::PulseOff, drag::SPRING_PULSE_OFF),
                    (drag::SpringVisual::PulseOn, drag::SPRING_PULSE_ON),
                    (drag::SpringVisual::PulseOff, drag::SPRING_SETTLE),
                ] {
                    let keep = this
                        .update(cx, |s, cx| {
                            if let Some(sp) = &mut s.drag.spring
                                && sp.card_id == target_id
                            {
                                sp.visual = phase;
                                cx.notify();
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if !keep {
                        return;
                    }
                    executor.timer(dur).await;
                }
            }
            let _ = this.update_in(cx, |s, window, cx| {
                if !cx.has_active_drag() {
                    return;
                }
                if let Some(sp) = &mut s.drag.spring
                    && sp.card_id == target_id
                    && sp.visual != drag::SpringVisual::Fired
                {
                    sp.visual = drag::SpringVisual::Fired;
                    s.show_card(&target_id, None, window, cx);
                    cx.notify();
                }
            });
        });
        self.spring_task = Some(task);
        true
    }

    fn handle_card_drop(&mut self, drag: &CardDrag, cx: &mut Context<Self>) {
        let target = self.drag.target.take();
        self.clear_drag_immediate();
        if let Some(drag::DragTarget::Slot(slot)) = target {
            self.move_card_at(&drag.card, slot.place, slot.placement, cx);
        }
        cx.notify();
    }

    fn handle_pane_drop(&mut self, drag: &PaneDrag, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.drag.target.take();
        self.clear_drag_immediate();
        match target {
            Some(drag::DragTarget::SpringCard { card_id, .. }) => {
                self.drop_pane(drag.tab, PaneDrop::CombineInto { card_id }, window, cx);
            }
            Some(drag::DragTarget::Slot(slot)) => {
                self.drop_pane(
                    drag.tab,
                    PaneDrop::Standalone {
                        place: Some(slot.place),
                        placement: slot.placement,
                    },
                    window,
                    cx,
                );
            }
            None => {}
        }
        cx.notify();
    }

    fn close_terminal(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.close_terminal(chat, cx));
    }

    fn remove_card(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.remove_card(id, cx));
    }

    fn remove_space(&mut self, space: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.remove_space(space, cx));
    }

    /// A new Space on `machine` (card `with` filed into it), its name open for editing.
    fn new_space(
        &mut self,
        machine: Machine,
        with: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let space = self.sessions.update(cx, |s, cx| {
            s.new_space(machine, tr("puppytwo.sidebar.newSpace").into(), with, cx)
        });
        self.begin_rename(Naming::Space(space), window, cx);
    }

    fn begin_rename(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let library = self.sessions.read(cx).library();
        let name = match &naming {
            Naming::Space(id) => library.space(id).map(|s| s.name.clone()),
            Naming::Card(id) => library
                .card(id)
                .map(|c| c.title().unwrap_or_default().to_owned()),
        };
        let Some(name) = name else {
            return;
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", false, 80, window, cx);
            input.submit_on_enter = true;
            input.set_text(name, cx);
            input
        });
        cx.subscribe(&input, |s, _, event, cx| {
            if matches!(event, InputEvent::Submit) {
                s.commit_rename(cx);
            }
        })
        .detach();
        let focus = input.read(cx).focus_handle(cx);
        cx.on_blur(&focus, window, |s, _, cx| s.commit_rename(cx))
            .detach();
        focus.focus(window, cx);
        self.renaming = Some((naming, input));
        self.mark_dirty(cx);
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some((naming, input)) = self.renaming.take() else {
            return;
        };
        let name = input.read(cx).text().to_owned();
        self.sessions.update(cx, |s, cx| match naming {
            Naming::Space(id) => s.rename_space(&id, &name, cx),
            Naming::Card(id) => s.rename_card(&id, &name, cx),
        });
        self.mark_dirty(cx);
    }

    fn open_menu(&mut self, target: MenuTarget, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.customizing = None;
        let same = self.menu.as_ref().is_some_and(|m| m.target == target);
        self.menu = (!same).then_some(SidebarMenu { target, at });
        cx.notify();
    }

    // ------------------------------------------------------------ drawing

    fn status_mark(mark: Mark, id: &str, size: f32) -> AnyElement {
        let kind = match mark {
            Mark::Running => SidebarStatusKind::Running,
            Mark::Waiting => SidebarStatusKind::Waiting,
            Mark::Failed => SidebarStatusKind::Failed,
            Mark::Unread => SidebarStatusKind::Unread,
        };
        SidebarStatusMark::new(kind, SharedString::from(format!("agent-sidebar-{id}")))
            .size(size)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &self,
        s: &Sessions,
        card: &Card,
        _place: &Place,
        index: usize,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = card.id.clone();
        let draft = card.is_draft();
        let title: SharedString = card
            .title()
            .map_or_else(|| tr("puppytwo.sidebar.newChat").to_owned(), str::to_owned)
            .into();
        let shown = s.shown() == Some(id.as_str());
        let menu_open = !ghost
            && self
                .menu
                .as_ref()
                .is_some_and(|m| m.target == MenuTarget::Card(id.clone()));
        let renaming = (!ghost)
            .then(|| {
                self.renaming
                    .as_ref()
                    .filter(|(n, _)| *n == Naming::Card(id.clone()))
                    .map(|(_, input)| input.clone())
            })
            .flatten();
        let row_id = if ghost {
            SharedString::from(format!("agent-sidebar-ghost-card-{id}"))
        } else {
            SharedString::from(format!("agent-sidebar-card-{id}"))
        };
        let card_mark = s.card_mark(card);
        let unread = !draft && card_mark == Some(Mark::Unread);
        let card_mark_style = self
            .preferences
            .read(cx)
            .state
            .experimental
            .left_sidebar_card_mark;
        let row_group = SharedString::from(format!("sidebar-row-{row_id}"));
        let leading_mark = card_mark::render_card_mark(
            s,
            card,
            card_mark_style,
            shown,
            row_group,
            ghost,
            t,
            cx,
        );
        let mut row = SidebarRow::new(row_id)
            .variant(RowVariant::Nav)
            .selected(shown)
            .open(menu_open)
            .leading(div().mr(px(3.)).child(leading_mark))
            .text_color(if draft {
                t.subtle
            } else if unread {
                t.text
            } else {
                t.sidebar_text
            })
            .when(unread, |r| r.font_weight(FontWeight::SEMIBOLD));
        if !ghost {
            let selector = format!("agent-sidebar-row-{index}");
            let drag = CardDrag {
                card: id.clone(),
                title: title.clone(),
                icon: card.sessions.first().and_then(|c| s.icon_key(c, cx)),
                grab: Point::default(),
            };
            let (click, right_id) = (id.clone(), id.clone());
            row = row
                .debug_selector(move || selector.clone())
                .on_click(
                    cx.listener(move |s, _, window, cx| s.show_card(&click, None, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        s.open_menu(MenuTarget::Card(right_id.clone()), e.position, cx);
                    }),
                )
                .on_drag(drag, |drag, grab, _, cx| {
                    cx.new(|_| CardDrag {
                        grab,
                        ..drag.clone()
                    })
                });
        }
        let front = s.focused(card).or(card.sessions.first());
        let cloud_pid = front.and_then(|c| c.cloud_project.as_deref());
        let is_team_cloud = cloud_pid.is_some_and(|pid| s.is_team_cloud(pid, cx));
        let current_user = cloud_pid.and_then(|pid| s.current_cloud_user(pid, cx));
        let is_teammate = front.is_some_and(|c| {
            c.owner_user_id.as_deref().is_some_and(|uid| {
                !uid.is_empty()
                    && current_user
                        .as_deref()
                        .is_some_and(|me| !me.is_empty() && uid != me)
            })
        });
        let is_locked_own =
            is_team_cloud && !is_teammate && !draft && front.is_some_and(|c| !c.shared);

        row = match renaming {
            Some(input) => row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(input),
            ),
            None if is_locked_own => {
                let lock_selector = format!("agent-sidebar-lock-{id}");
                row.child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(4.))
                        .child(div().min_w_0().truncate().child(title))
                        .child(
                            div()
                                .when(!ghost, |d| {
                                    d.debug_selector(move || lock_selector.clone())
                                })
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .child(
                                    Icon::new("lock-keyhole")
                                        .with_size(px(11.))
                                        .stroke(1.8)
                                        .color(t.subtle),
                                ),
                        ),
                )
            }
            None => row.label(title),
        };
        // Mark exceptions only: teammate tasks carry the owner's small circular
        // avatar on the right (before the status indicator); own unlocked tasks
        // stay completely clean.
        if is_teammate
            && let Some(session) = front
        {
            let owner_name = session
                .owner_name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    session
                        .owner_user_id
                        .as_deref()
                        .filter(|uid| !uid.is_empty())
                        .map(|uid| uid.chars().take(8).collect())
                })
                .unwrap_or_else(|| tr("cloud.agent.sender.teammate").to_owned());
            let tone_key = session
                .owner_user_id
                .as_deref()
                .unwrap_or(&owner_name);
            let owner_selector = format!("agent-sidebar-owner-{id}");
            let tip = tf(
                "cloud.agent.task.ownerTag",
                &[("name", Arg::Text(owner_name.clone()))],
            );
            let owner_el_id = if ghost {
                SharedString::from(format!("agent-sidebar-ghost-owner-{id}"))
            } else {
                SharedString::from(format!("agent-sidebar-owner-{id}"))
            };
            row = row.child(
                div()
                    .id(owner_el_id)
                    .when(!ghost, |d| {
                        d.debug_selector(move || owner_selector.clone())
                            .tooltip(tooltip(tip))
                    })
                    .flex_shrink_0()
                    .child(
                        PersonMark::new(
                            mark_tone(tone_key) as usize,
                            mark_initial(&owner_name),
                        )
                        .side(16.),
                    ),
            );
        }
        // The status sits after the name (and optional teammate avatar), in the
        // row's flow: the name truncates before it, and the hover actions push
        // it aside.
        if let Some(mark) = card_mark {
            let status_id = if ghost {
                format!("ghost-{id}")
            } else {
                id.clone()
            };
            row = row.child(
                div()
                    .flex_shrink_0()
                    .w(px(18.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::status_mark(mark, &status_id, 16.)),
            );
        }
        if !draft && !ghost {
            let menu_id = id.clone();
            row = row.action(
                RowActionButton::more(SharedString::from(format!("agent-sidebar-more-{id}")))
                    .label(tr("puppytwo.sidebar.more"))
                    .no_tooltip()
                    .open(menu_open)
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.open_menu(MenuTarget::Card(menu_id.clone()), e.position(), cx);
                    })),
            );
        }
        if ghost {
            return row.into_any_element();
        }
        // Restrained, borderless neutral surface feedback only when a chat pane
        // is dwelling / double-pulsing to spring-load into this card.
        if let Some(spring) = self.drag.spring_visual_for(&id) {
            let spring_fill = match spring {
                drag::SpringVisual::Hover => Some(t.hover),
                drag::SpringVisual::PulseOn => Some(if t.dark {
                    theme::alpha(t.text, 0.13)
                } else {
                    theme::alpha(t.text, 0.085)
                }),
                drag::SpringVisual::PulseOff | drag::SpringVisual::Fired => None,
            };
            if let Some(fill_color) = spring_fill {
                row = row.bg(fill_color);
            }
            let spring_sel = format!("agent-sidebar-spring-{id}");
            row = row.child(
                div()
                    .debug_selector(move || spring_sel.clone())
                    .absolute()
                    .size_0(),
            );
        }
        if self.drag.hides_card(&id) {
            return div().w_full().min_w_0().invisible().child(row).into_any_element();
        }
        row.into_any_element()
    }

    /// Opens a fresh blank chat on the computer holding the currently selected
    /// card, defaulting to `This Mac` when nothing is selected.
    pub(in crate::app) fn new_chat_in_active_machine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self.sessions.read(cx).active_machine();
        match machine {
            Machine::Cloud(project_id) => self.new_cloud_chat(project_id, window, cx),
            _ => self.new_local_chat(window, cx),
        }
    }

    /// Opens a fresh blank chat page on `This Mac` (triggered by the heading's `+` action).
    fn new_local_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.customizing = None;
        self.account_menu_open = false;
        self.local_folded = false;
        self.layout_dirty = true;
        self.new_session(None, window, cx);
    }

    /// Opens a fresh blank chat page on a Cloud Computer (triggered by the heading's `+` action).
    fn new_cloud_chat(
        &mut self,
        project_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.customizing = None;
        self.account_menu_open = false;
        self.cloud_folded.insert(project_id.clone(), false);
        self.sessions.update(cx, |s, cx| {
            s.new_session_on(Machine::cloud(project_id), None, window, cx);
        });
        self.mark_dirty(cx);
    }

    #[allow(dead_code)]
    fn open_cloud_project(
        &mut self,
        project_id: String,
        new_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.customizing = None;
        self.account_menu_open = false;
        self.cloud_folded.insert(project_id.clone(), false);
        let live = self.sessions.read(cx).is_cloud_live(&project_id, cx);
        self.sessions.update(cx, |s, cx| {
            s.activate_cloud_machine(project_id.clone(), new_chat, window, cx);
        });
        if new_chat && !live {
            cx.emit(AgentSidebarEvent::OpenCloudProject {
                project_id,
                new_chat: true,
            });
        }
        self.mark_dirty(cx);
    }

    fn sync_cloud_sessions_if_needed(&self, project_id: &str, cx: &mut Context<Self>) {
        if !self.sessions.read(cx).is_cloud_live(project_id, cx) {
            cx.emit(AgentSidebarEvent::SyncCloudSessions(project_id.to_owned()));
        }
    }

    fn toggle_cloud_project_folded(
        &mut self,
        project_id: String,
        currently_expanded: bool,
        cx: &mut Context<Self>,
    ) {
        if !currently_expanded {
            self.sync_cloud_sessions_if_needed(&project_id, cx);
        }
        self.cloud_folded.insert(project_id, currently_expanded);
        self.mark_dirty(cx);
    }

    /// Shared User / Account footer decoupled from IDE View's chrome and
    /// powered by [`crate::app::user_account`].
    fn render_account_footer(&self, t: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let content: AnyElement = match user_account::state(cx) {
            UserAccountState::Unavailable => return None,
            UserAccountState::SignedOut => SidebarRow::new("agent-sidebar-sign-in")
                .debug_selector(|| "agent-sidebar-sign-in".into())
                .variant(RowVariant::Launcher)
                .icon(Icon::new("log-in").small().stroke(1.75))
                .label(tr("cloud.auth.signIn"))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.menu = None;
                    cx.emit(AgentSidebarEvent::SignIn);
                }))
                .into_any_element(),
            UserAccountState::SignedIn { email } => {
                let display_label = if email.is_empty() {
                    tr("settings.sidebar.account").to_owned()
                } else {
                    email.clone()
                };
                let avatar = div()
                    .size(px(metric::SIDEBAR_ICON_SLOT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(user_account::avatar(&email, 20.));
                let trigger = SidebarRow::new("agent-sidebar-account")
                    .debug_selector(|| "agent-sidebar-account".into())
                    .variant(RowVariant::Launcher)
                    .open(self.account_menu_open)
                    .leading(avatar)
                    .label(display_label)
                    .child(
                        Icon::new("chevrons-up-down")
                            .with_size(px(13.))
                            .stroke(1.7)
                            .color(t.subtle),
                    );
                let host = cx.weak_entity();
                let open = self.account_menu_open;
                let muted = t.muted;
                let mut popover = PopoverMenu::new("agent-sidebar-account-menu")
                    .w_full()
                    .anchor(Anchor::BottomLeft)
                    .offset(px(4.))
                    .open(open)
                    .on_open_change({
                        let host = host.clone();
                        move |opened, _, cx| {
                            let _ = host.update(cx, |s, cx| {
                                if s.account_menu_open != *opened {
                                    s.menu = None;
                                    s.account_menu_open = *opened;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .trigger(trigger);
                if open {
                    let on_account = {
                        let host = host.clone();
                        move |_: &mut Window, cx: &mut App| {
                            let _ = host.update(cx, |s, cx| {
                                s.account_menu_open = false;
                                cx.emit(AgentSidebarEvent::OpenSettings(Page::Account));
                                cx.notify();
                            });
                        }
                    };
                    let on_settings = {
                        let host = host.clone();
                        move |_: &mut Window, cx: &mut App| {
                            let _ = host.update(cx, |s, cx| {
                                s.account_menu_open = false;
                                cx.emit(AgentSidebarEvent::OpenSettings(Page::General));
                                cx.notify();
                            });
                        }
                    };
                    popover = popover.menu(move |menu, _, _| {
                        user_account::fill_account_menu(menu, email, muted, on_account, on_settings)
                    });
                }
                popover.into_any_element()
            }
        };
        Some(
            div()
                .id("agent-sidebar-account-footer")
                .w_full()
                .flex_shrink_0()
                .px(px(metric::SIDEBAR_ROW_LEFT_GAP))
                .py(px(6.))
                .child(content)
                .into_any_element(),
        )
    }

    fn render_menu(&self, s: &Sessions, cx: &Context<Self>) -> Option<AnyElement> {
        let open = self.menu.as_ref()?;
        let this = cx.weak_entity();
        let act = |f: fn(&mut Self, &mut Window, &mut Context<Self>, &str), arg: String| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |s, cx| f(s, window, cx, &arg));
            }
        };
        let mut menu = Menu::new("agent-sidebar-menu")
            .variant(MenuVariant::SidebarAction)
            .w(px(204.));
        match &open.target {
            MenuTarget::Card(id) => {
                let card = s.library().card(id)?;
                let card_machine = card.machine.clone();
                let running = s.card_busy(card);
                let others: Vec<(String, String)> = s
                    .library()
                    .spaces_of(&card.machine)
                    .filter(|s| Some(&s.id) != card.space.as_ref())
                    .map(|s| (s.id.clone(), s.name.clone()))
                    .collect();
                menu = menu.item(
                    MenuItem::new(tr("puppytwo.sidebar.renameCard"))
                        .icon("pencil")
                        .on_click(act(
                            |s, window, cx, id| {
                                s.begin_rename(Naming::Card(id.to_owned()), window, cx)
                            },
                            id.clone(),
                        )),
                );
                let (weak, row, menu_machine) = (this.clone(), id.clone(), card_machine.clone());
                menu = menu.item(
                    MenuItem::new(tr("puppytwo.sidebar.moveTo"))
                        .icon("folder-input")
                        .submenu(move |_, _| {
                            let mut sub = Menu::new("agent-sidebar-move-to")
                                .variant(MenuVariant::SidebarAction)
                                .w(px(204.));
                            for (space, name) in &others {
                                let (weak, row, space, machine) = (
                                    weak.clone(),
                                    row.clone(),
                                    space.clone(),
                                    menu_machine.clone(),
                                );
                                sub =
                                    sub.item(MenuItem::new(name.clone()).icon("layers").on_click(
                                        move |_, cx| {
                                            let _ = weak.update(cx, |s, cx| {
                                                s.menu = None;
                                                let place = Place {
                                                    machine: machine.clone(),
                                                    space: Some(space.clone()),
                                                };
                                                s.move_card(&row, place, None, cx);
                                            });
                                        },
                                    ));
                            }
                            let (weak, row, machine) =
                                (weak.clone(), row.clone(), menu_machine.clone());
                            sub.item(
                                MenuItem::new(tr("puppytwo.sidebar.moveToNewSpace"))
                                    .icon("plus")
                                    .on_click(move |window, cx| {
                                        let _ = weak.update(cx, |s, cx| {
                                            s.new_space(
                                                machine.clone(),
                                                Some(row.clone()),
                                                window,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                        }),
                );
                if card.space.is_some() {
                    let loose_machine = card_machine;
                    let weak_out = this.clone();
                    let row_out = id.clone();
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.sidebar.moveOut"))
                            .icon("arrow-left")
                            .on_click(move |_, cx| {
                                let _ = weak_out.update(cx, |s, cx| {
                                    s.menu = None;
                                    s.move_card(
                                        &row_out,
                                        Place::loose(loose_machine.clone()),
                                        None,
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                // Visibility toggle for own started tasks on a Team Cloud Computer:
                // - Unlocked -> "Lock, only me" (immediate, no dialog).
                // - Locked   -> "Share with team" (confirmation dialog).
                let front = s.focused(card).or(card.sessions.first());
                if let Some(session) = front
                    && let Some(project_id) = session.cloud_project.as_deref()
                    && let Some(thread_id) = session.thread_id()
                    && !card.is_draft()
                    && s.is_team_cloud(project_id, cx)
                {
                    let current_user = s.current_cloud_user(project_id, cx);
                    let is_teammate = session.owner_user_id.as_deref().is_some_and(|uid| {
                        !uid.is_empty()
                            && current_user
                                .as_deref()
                                .is_some_and(|me| !me.is_empty() && uid != me)
                    });
                    if !is_teammate {
                        let pid = project_id.to_owned();
                        let tid = thread_id.to_owned();
                        if session.shared {
                            let weak_lock = this.clone();
                            menu = menu.separator().item(
                                MenuItem::new(tr("cloud.agent.task.lockMenu"))
                                    .selector("agent-sidebar-card-lock")
                                    .icon("lock-keyhole")
                                    .detail(tr("cloud.agent.task.lockDetail"))
                                    .on_click(move |_, cx| {
                                        let _ = weak_lock.update(cx, |s, cx| {
                                            s.menu = None;
                                            s.sessions.update(cx, |sess, cx| {
                                                sess.set_cloud_session_visibility(
                                                    pid.clone(),
                                                    tid.clone(),
                                                    false,
                                                    cx,
                                                );
                                            });
                                            cx.notify();
                                        });
                                    }),
                            );
                        } else {
                            let weak_unlock = this.clone();
                            let card_title = card
                                .title()
                                .map(str::to_owned)
                                .unwrap_or_else(|| tr("puppytwo.sidebar.newChat").to_owned());
                            menu = menu.separator().item(
                                MenuItem::new(tr("cloud.agent.task.unlockMenu"))
                                    .selector("agent-sidebar-card-unlock")
                                    .icon("users")
                                    .on_click(move |_, cx| {
                                        let _ = weak_unlock.update(cx, |s, cx| {
                                            s.menu = None;
                                            s.unlock_confirm = Some(UnlockConfirm {
                                                project_id: pid.clone(),
                                                thread_id: tid.clone(),
                                                title: card_title.clone(),
                                            });
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                    }
                }
                // A card that is one terminal closes it; others delete from the sidebar.
                let terminal = (card.sessions.len() == 1 && card.sessions[0].is_terminal())
                    .then(|| card.sessions[0].id.clone());
                let last = match terminal {
                    Some(chat) => MenuItem::new(tr("puppytwo.pane.closeTerminal"))
                        .icon("x")
                        .on_click(act(|s, _, cx, chat| s.close_terminal(chat, cx), chat)),
                    None => {
                        let mut delete = MenuItem::new(tr("puppytwo.sidebar.delete"))
                            .icon("trash-2")
                            .danger()
                            .disabled(running)
                            .on_click(act(|s, _, cx, id| s.remove_card(id, cx), id.clone()));
                        if running {
                            delete = delete.detail(tr("puppytwo.sidebar.stillRunning"));
                        }
                        delete
                    }
                };
                menu = menu.separator().item(last);
            }
            MenuTarget::Space(space) => {
                let running = s
                    .library()
                    .cards
                    .iter()
                    .filter(|c| c.space.as_ref() == Some(space))
                    .any(|c| s.card_busy(c));
                menu = menu
                    .item(
                        MenuItem::new(tr("puppytwo.sidebar.newChatHere"))
                            .icon("plus")
                            .on_click(act(
                                |s, window, cx, space| {
                                    s.menu = None;
                                    s.new_session(Some(space.to_owned()), window, cx)
                                },
                                space.clone(),
                            )),
                    )
                    .item(
                        MenuItem::new(tr("puppytwo.sidebar.rename"))
                            .icon("pencil")
                            .on_click(act(
                                |s, window, cx, space| {
                                    s.begin_rename(Naming::Space(space.to_owned()), window, cx)
                                },
                                space.clone(),
                            )),
                    );
                let mut delete = MenuItem::new(tr("puppytwo.sidebar.deleteSpace"))
                    .icon("trash-2")
                    .danger()
                    .disabled(running)
                    .on_click(act(
                        |s, _, cx, space| s.remove_space(space, cx),
                        space.clone(),
                    ));
                if running {
                    delete = delete.detail(tr("puppytwo.sidebar.stillRunning"));
                }
                menu = menu.separator().item(delete);
            }
            MenuTarget::LocalMachine => {
                let entries = self.visible_cloud_entries(s, cx);
                let cloud_ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
                let identity = s
                    .library()
                    .resolve_computer_identities(&cloud_ids)
                    .remove("local")
                    .unwrap_or_else(ComputerIdentity::local_default);
                let default_name = crate::app::agent_bench::this_machine_label().to_owned();
                let at = open.at;
                let weak_inspect_files = this.clone();
                let weak_inspect_settings = this.clone();
                let weak_new_space = this.clone();
                let weak_customize = this.clone();
                let weak_new_machine = this.clone();
                let cloud_ready = crate::features::flags::cloud_enabled(&self.preferences, cx)
                    && matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
                menu = menu
                    .item(
                        MenuItem::new(tr("puppytwo.computer.openFiles"))
                            .selector("agent-sidebar-inspect-files")
                            .icon("folder")
                            .on_click(move |_, cx| {
                                let _ = weak_inspect_files.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::InspectComputer {
                                        machine: Machine::Local,
                                        surface: InspectComputerSurface::Files,
                                        new_chat: false,
                                    });
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        MenuItem::new(tr("puppytwo.computer.openSettings"))
                            .selector("agent-sidebar-inspect-settings")
                            .icon("settings")
                            .on_click(move |_, cx| {
                                let _ = weak_inspect_settings.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::InspectComputer {
                                        machine: Machine::Local,
                                        surface: InspectComputerSurface::Settings,
                                        new_chat: false,
                                    });
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        MenuItem::new(tr("puppytwo.sidebar.newSpace"))
                            .icon("layers")
                            .on_click(move |window, cx| {
                                let _ = weak_new_space.update(cx, |s, cx| {
                                    s.new_space(Machine::Local, None, window, cx)
                                });
                            }),
                    );
                if cloud_ready {
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.place.newCloudMachine"))
                            .selector("agent-sidebar-new-cloud-machine")
                            .icon("plus")
                            .on_click(move |_, cx| {
                                let _ = weak_new_machine.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::NewCloudMachine);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu = menu
                    .separator()
                    .item(
                        MenuItem::new(tr("puppytwo.computer.customize"))
                            .selector("agent-sidebar-customize-computer")
                            .icon("sliders-horizontal")
                            .on_click(move |window, cx| {
                                let _ = weak_customize.update(cx, |s, cx| {
                                    s.begin_customize(
                                        "local".into(),
                                        default_name.clone(),
                                        identity.clone(),
                                        at,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
            }
            MenuTarget::CloudMachine(project_id) => {
                let entries = self.visible_cloud_entries(s, cx);
                let cloud_ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
                let identity = s
                    .library()
                    .resolve_computer_identities(&cloud_ids)
                    .remove(project_id)
                    .unwrap_or_else(ComputerIdentity::local_default);
                let entry = entries.iter().find(|e| &e.id == project_id);
                let default_name = entry
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
                let display_name = identity
                    .name
                    .clone()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| default_name.clone());
                let can_delete = entry.is_some_and(|e| e.can_delete);
                let at = open.at;
                let custom_id = project_id.clone();
                let files_id = project_id.clone();
                let screen_id = project_id.clone();
                let settings_id = project_id.clone();
                let delete_id = project_id.clone();
                let weak_inspect_files = this.clone();
                let weak_inspect_screen = this.clone();
                let weak_inspect_settings = this.clone();
                let weak_customize = this.clone();
                let weak_new_machine = this.clone();
                let weak_delete = this.clone();
                let screen_on =
                    crate::features::flags::cloud_screen_enabled(&self.preferences, cx);
                menu = menu.item(
                    MenuItem::new(tr("puppytwo.computer.openFiles"))
                        .selector("agent-sidebar-inspect-files")
                        .icon("folder")
                        .on_click(move |_, cx| {
                            let id = files_id.clone();
                            let _ = weak_inspect_files.update(cx, |s, cx| {
                                s.menu = None;
                                cx.emit(AgentSidebarEvent::InspectComputer {
                                    machine: Machine::Cloud(id),
                                    surface: InspectComputerSurface::Files,
                                    new_chat: false,
                                });
                                cx.notify();
                            });
                        }),
                );
                if screen_on {
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.computer.openScreen"))
                            .selector("agent-sidebar-inspect-screen")
                            .icon("monitor")
                            .on_click(move |_, cx| {
                                let id = screen_id.clone();
                                let _ = weak_inspect_screen.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::InspectComputer {
                                        machine: Machine::Cloud(id),
                                        surface: InspectComputerSurface::Screen,
                                        new_chat: false,
                                    });
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu = menu
                    .item(
                        MenuItem::new(tr("puppytwo.computer.openSettings"))
                            .selector("agent-sidebar-inspect-settings")
                            .icon("settings")
                            .on_click(move |_, cx| {
                                let id = settings_id.clone();
                                let _ = weak_inspect_settings.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::InspectComputer {
                                        machine: Machine::Cloud(id),
                                        surface: InspectComputerSurface::Settings,
                                        new_chat: false,
                                    });
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        MenuItem::new(tr("puppytwo.sidebar.newChat"))
                            .icon("plus")
                            .on_click(act(
                                |s, window, cx, id| s.new_cloud_chat(id.to_owned(), window, cx),
                                project_id.clone(),
                            )),
                    )
                    .item(
                        MenuItem::new(tr("puppytwo.sidebar.newSpace"))
                            .icon("layers")
                            .on_click(act(
                                |s, window, cx, id| {
                                    s.new_space(Machine::Cloud(id.to_owned()), None, window, cx)
                                },
                                project_id.clone(),
                            )),
                    )
                    .item(
                        MenuItem::new(tr("puppytwo.place.newCloudMachine"))
                            .selector("agent-sidebar-new-cloud-machine")
                            .icon("plus")
                            .on_click(move |_, cx| {
                                let _ = weak_new_machine.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::NewCloudMachine);
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        MenuItem::new(tr("puppytwo.computer.customize"))
                            .selector("agent-sidebar-customize-computer")
                            .icon("sliders-horizontal")
                            .on_click(move |window, cx| {
                                let _ = weak_customize.update(cx, |s, cx| {
                                    s.begin_customize(
                                        custom_id.clone(),
                                        default_name.clone(),
                                        identity.clone(),
                                        at,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
                if can_delete {
                    menu = menu.separator().item(
                        MenuItem::new(tr("puppytwo.computer.delete"))
                            .selector("agent-sidebar-delete-computer")
                            .icon("trash-2")
                            .danger()
                            .on_click(move |_, cx| {
                                let id = delete_id.clone();
                                let name = display_name.clone();
                                let _ = weak_delete.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::DeleteCloudMachine {
                                        project_id: id,
                                        name,
                                    });
                                    cx.notify();
                                });
                            }),
                    );
                }
            }
        }
        let (escape, dismiss) = (this.clone(), this.clone());
        let menu = menu
            .keyboard_navigation()
            .on_escape(move |_, cx| {
                let _ = escape.update(cx, |s, cx| {
                    s.menu = None;
                    cx.notify();
                });
            })
            .on_dismiss(move |_, cx| {
                let _ = dismiss.update(cx, |s, cx| {
                    s.menu = None;
                    cx.notify();
                });
            });
        Some(
            AnchoredMenu::new("agent-sidebar-menu-anchor", open.at, menu)
                .on_dismiss(move |_, cx| {
                    let _ = this.update(cx, |s, cx| {
                        s.menu = None;
                        cx.notify();
                    });
                })
                .into_any_element(),
        )
    }

    fn render_unlock_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let confirm = self.unlock_confirm.as_ref()?.clone();
        let t = cx.palette();
        let m = theme::ty();
        let this_close = cx.weak_entity();
        let this_cancel = cx.weak_entity();
        let this_confirm = cx.weak_entity();
        let title = tf(
            "cloud.agent.task.unlockConfirmTitle",
            &[("title", Arg::Text(confirm.title.clone()))],
        );
        let pid = confirm.project_id.clone();
        let tid = confirm.thread_id.clone();
        Some(
            Dialog::new("agent-sidebar-unlock-confirm")
                .width(400.)
                .title(title)
                .on_close(move |_, cx| {
                    let _ = this_close.update(cx, |s, cx| {
                        s.unlock_confirm = None;
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .debug_selector(|| "agent-sidebar-unlock-dialog".into())
                        .text_size(px(m.right.caption))
                        .line_height(px(m.right.caption_line_height))
                        .text_color(t.muted)
                        .whitespace_normal()
                        .child(tr("cloud.agent.task.unlockConfirmBody")),
                )
                .footer(
                    Button::new("agent-sidebar-unlock-cancel")
                        .debug_selector(|| "agent-sidebar-unlock-cancel".into())
                        .variant(ButtonVariant::Secondary)
                        .label(tr("common.action.cancel"))
                        .on_click(move |_, _, cx| {
                            let _ = this_cancel.update(cx, |s, cx| {
                                s.unlock_confirm = None;
                                cx.notify();
                            });
                        }),
                )
                .footer(
                    Button::new("agent-sidebar-unlock-confirm-btn")
                        .debug_selector(|| "agent-sidebar-unlock-confirm-btn".into())
                        .variant(ButtonVariant::Solid)
                        .label(tr("cloud.agent.task.unlockConfirmAction"))
                        .on_click(move |_, _, cx| {
                            let _ = this_confirm.update(cx, |s, cx| {
                                s.unlock_confirm = None;
                                s.sessions.update(cx, |sess, cx| {
                                    sess.set_cloud_session_visibility(
                                        pid.clone(),
                                        tid.clone(),
                                        true,
                                        cx,
                                    );
                                });
                                cx.notify();
                            });
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
impl AgentSidebar {
    pub fn motion(&self) -> &motion::SidebarMotion {
        &self.motion
    }
    pub(in crate::app) fn drag_row_offset(&self, key: &str) -> f32 {
        self.drag.slides.offset(key)
    }
    pub(in crate::app) fn spring_target(&self) -> Option<(String, bool)> {
        self.drag
            .spring
            .as_ref()
            .map(|s| (s.card_id.clone(), s.visual == drag::SpringVisual::Fired))
    }
}

impl Render for AgentSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.drag.active.is_some() && !cx.has_active_drag() {
            self.drag.active = None;
            self.drag.target = None;
            self.drag.spring = None;
            self.spring_task = None;
        }
        self.ensure_layout(window, cx);
        let slide_targets = self.drag.compute_row_targets(&self.layout);
        if self.drag.slides.sync(&slide_targets, !cx.reduce_motion()) {
            window.request_animation_frame();
        }
        if let Some((_, started)) = &self.arrived_machine {
            if cx.reduce_motion() || started.elapsed() >= std::time::Duration::from_millis(1600) {
                self.arrived_machine = None;
            } else {
                window.request_animation_frame();
            }
        }
        let t = cx.palette();
        let pinned = self.render_pinned_overlay(&t, cx);
        let weak = cx.weak_entity();
        let list_el = list(self.list_state.clone(), move |index, _, cx| {
            weak.update(cx, |s, cx| {
                let t = cx.palette();
                s.render_virtual_row(index, &t, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full();
        let s = self.sessions.read(cx);
        let account_footer = self.render_account_footer(&t, cx);
        let menu = self.render_menu(s, cx);
        let customize_sheet = self.render_customize_sheet(cx);
        let unlock_dialog = self.render_unlock_dialog(cx);
        v_flex()
            .id("agent-sidebar")
            .debug_selector(|| "agent-sidebar".into())
            .relative()
            .size_full()
            .bg(t.sidebar)
            .text_color(t.sidebar_text)
            .child(self.render_new_chat_row(&t, cx))
            .when(self.search_open, |d| d.child(self.render_search(&t, cx)))
            .child(
                div()
                    .id("agent-sidebar-scroll-frame")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move::<CardDrag>(cx.listener(
                        |s, e: &DragMoveEvent<CardDrag>, _, cx| {
                            let card_id = e.drag(cx).card.clone();
                            s.on_card_drag_move(&card_id, e.bounds, e.event.position, cx);
                        },
                    ))
                    .on_drag_move::<PaneDrag>(cx.listener(
                        |s, e: &DragMoveEvent<PaneDrag>, window, cx| {
                            let tab = e.drag(cx).tab;
                            s.on_pane_drag_move(tab, e.bounds, e.event.position, window, cx);
                        },
                    ))
                    .on_drop(cx.listener(|s, drag: &CardDrag, _, cx| {
                        s.handle_card_drop(drag, cx);
                    }))
                    .on_drop(cx.listener(|s, drag: &PaneDrag, window, cx| {
                        s.handle_pane_drop(drag, window, cx);
                    }))
                    .child(list_el)
                    .children(pinned)
                    .child(crate::ui::scrollbar::vertical(
                        "agent-sidebar-scrollbar",
                        &self.list_state,
                    )),
            )
            .children(account_footer)
            .children(menu)
            .children(customize_sheet)
            .children(unlock_dialog)
    }
}

/// Column wrapper placing [`AgentSidebar`] in the start pane (with optional
/// headerless top drag strip).
#[derive(IntoElement)]
pub(in crate::app) struct AgentSidebarColumn {
    header: Option<AnyElement>,
    sidebar: Entity<AgentSidebar>,
}
impl AgentSidebarColumn {
    pub fn new(sidebar: Entity<AgentSidebar>) -> Self {
        Self {
            header: None,
            sidebar,
        }
    }
    pub fn header(mut self, header: Option<AnyElement>) -> Self {
        self.header = header;
        self
    }
}
impl RenderOnce for AgentSidebarColumn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_header = self.header.is_some();
        v_flex()
            .size_full()
            .bg(cx.palette().sidebar)
            .when_some(self.header, |d, header| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .occlude()
                        .cursor(CursorStyle::Arrow)
                        .child(header),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(!has_header, |d| d.size_full())
                    .child(self.sidebar.cached(fill())),
            )
    }
}
