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
//! its own. A path group projects the session's actual working directory.
//! Moving a card into a Space never grants access to a different folder.
//!
//! The sidebar only draws: what it lists and how each session stands come
//! from the [`Sessions`] store, and what the user does here goes to the
//! store as a command. Menus and names being edited are its own.
use super::agent_bench::CloudConnectionState;
use super::fill;
use super::sessions::{
    Card, CardPlacement, Machine, Mark, PaneDrop, Place, SessionGroup, Sessions,
};
use super::user_account::{self, UserAccountState};
use crate::theme::visuals;
use crate::{
    features::{
        agent_bench::{CardDrag, Id, PaneDrag},
        cloud::{CatalogState, CloudCatalog},
        settings::{Page, PreferencesStore},
        ui_templates::{self, TemplateStore},
    },
    localization::{Arg, t as tr, tf},
    theme::{self, Theme, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            AnchoredMenu, ComputerIdentity, ComputerMark, Icon, Menu, MenuItem, MenuVariant,
            PersonMark, PopoverMenu, ProductIcon, RowActionButton, RowVariant, SidebarRow,
            SidebarStatusKind, SidebarStatusMark, Spinner, tooltip,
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
use std::collections::{HashMap, HashSet};

mod account_billing;
mod arc_dock;
mod card_mark;
mod card_row;
mod customize;
mod drag;
mod edges;
mod group_history;
mod layout;
mod list;
mod model;
mod motion;
mod overview;
mod path_groups;
mod rail;
mod recent;
mod remote_projects;
mod renderer;
mod strategies;
mod template_labels;

/// Which computer resource surface to open when inspecting a computer from the left sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum InspectComputerSurface {
    Files,
    Screen,
    Settings,
}

/// What Puppy Two's Agent sidebar asks of the window shell.
pub(in crate::app) enum AgentSidebarEvent {
    ToggleOverview,
    CreateOrganization,
    EnterComputer(Machine),
    /// Opens a fresh chat on the active card's computer (or `This Mac` when nothing is selected).
    NewThread,
    /// Opens ADE View's "New cloud machine" sheet (`ade-new-machine/v1.html`).
    NewCloudMachine,
    /// Brings the live provisioning status sheet for the currently creating
    /// Cloud Machine to the foreground without entering the machine.
    ShowCreatingMachineStatus,
    /// Asks the window to open the permanent delete confirmation dialog for a
    /// Cloud Computer (`project.delete` capability required).
    DeleteCloudMachine {
        project_id: String,
        name: String,
    },
    /// A project selection is bound to this window and login, including
    /// clicks delivered after the picker has disappeared.
    SelectRemoteMachine {
        device: String,
        authority: String,
        generation: u64,
    },
    OpenRemoteProject {
        device: String,
        folder: String,
        authority: String,
        generation: u64,
    },
    /// Restore the chosen computer and open the requested drawer surface.
    InspectComputer {
        machine: Machine,
        surface: InspectComputerSurface,
    },
    /// Opens a hosted Cloud Project from the sidebar (optionally starting a
    /// fresh hosted task once inside).
    #[allow(dead_code)]
    OpenCloudProject {
        project_id: String,
        new_chat: bool,
    },
    /// Refreshes a folded Cloud Computer's session list over the lightweight
    /// Control Plane when the user expands its sidebar group (zero sandbox wake).
    SyncCloudSessions(String),
    /// Refreshes device status on expansion. Only entering an authorized
    /// path requests its conversation history from the Host.
    SyncRemoteSessions(String),
    /// Opens the Cloud project's "Add to chat" flow for `project_id` (ADE cloud machine menu):
    /// straight on one app's steps, or the list of apps (`None`).
    AddToChat(String, Option<crate::workspace::cloud::chat_apps::Platform>),
    /// Retries loading the shared Cloud Project catalog after a failure.
    RefreshCloudCatalog,
    /// Opens the shared Sign-In dialog from the sidebar's account footer.
    SignIn,
    AddComputer,
    TopUp,
    StorageFull(String),
    ManagePlan(String),
    /// Opens Settings from the sidebar footer or its account menu.
    OpenSettings(Page),
}
impl EventEmitter<AgentSidebarEvent> for AgentSidebar {}

pub(in crate::app) use crate::ui::components::peer_identity;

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
/// Inner indent for single-line cards in `MachineSections` so their 16px
/// Provider logo (`22..38px`, center `30px`) and title (`47px`) align
/// pixel-for-pixel with `ComputerMark` and `New chat`.
const SECTION_ICON_ALIGN_INSET: f32 = AVATAR_INSET + (AVATAR - ROW_MARK) / 2.;
/// Compact leading dot slot & gap for `TwoLine` rows when computer logos are
/// hidden or inside `ComputerRail`.
const TWO_LINE_COMPACT_DOT_SLOT: f32 = 10.;
const TWO_LINE_COMPACT_GAP: f32 = 5.;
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
/// A status mark on a sidebar row, folded heading or computer tile slot.
const STATUS_MARK: f32 = 16.;

/// What a card's, Space's, or Computer's menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum MenuTarget {
    AddComputer,
    MoreComputers { hidden: Vec<Machine>, retry: bool },
    Card(String),
    Space(String),
    LocalMachine,
    CloudMachine(String),
    RemoteMachine(String),
}
struct SidebarMenu {
    target: MenuTarget,
    at: Point<Pixels>,
}

/// The name being edited in place.
#[derive(Clone, Debug, PartialEq)]
enum Naming {
    Space(String),
    Card(String),
}

pub(super) struct AgentSidebar {
    dock: Option<arc_dock::Dock>,
    titlebar: std::cell::Cell<Option<rail::TitlebarSlots>>,
    overview: bool,
    overview_chat_open: bool,
    sessions: Entity<Sessions>,
    catalog: Entity<CloudCatalog>,
    preferences: Entity<PreferencesStore>,
    templates: Entity<TemplateStore>,
    view: std::sync::Arc<ui_templates::SidebarView>,
    card_skin: std::sync::Arc<ui_templates::Skin>,
    /// Cloud Project id currently opening in this window (if any).
    opening_cloud: Option<String>,
    /// Fallback display name for an active hosted Cloud Project not yet in `catalog`.
    active_cloud_name: Option<String>,
    /// Explicit user fold overrides per Cloud Computer id (`true` = folded,
    /// `false` = expanded). Absent entries expand while active/shown and fold otherwise.
    cloud_folded: HashMap<String, bool>,
    /// Explicit user fold overrides per Remote Physical Computer id (`true` = folded,
    /// `false` = expanded).
    remote_folded: HashMap<String, bool>,
    /// Whether the user folded This Mac's block.
    local_folded: bool,
    /// Machine keys (`"local"` or Cloud project id) whose "More (N)" preview cap
    /// has been expanded in `MachineSections` / `TwoLine`.
    section_expanded: HashSet<String>,
    /// Whether the shared bottom Account popover menu is open.
    account_menu_open: bool,
    account_billing: Option<account_billing::Readings>,
    menu: Option<SidebarMenu>,
    customizing: Option<customize::ComputerCustomize>,
    renaming: Option<(Naming, Entity<TextInput>)>,
    /// Virtualized list scroll state (renders only visible rows; clamps scroll
    /// offsets immediately in its wheel handler so top sticky headers never flicker).
    list_state: ListState,
    /// Cached flat row layout rebuilt only when sidebar data, folds, search,
    /// density, or disclosure motion changes — never while scrolling.
    layout: layout::SidebarLayout,
    layout_dirty: bool,
    folded_groups: HashSet<recent::Group>,
    history: Option<group_history::History>,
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
        let computers = crate::features::cloud::global_computer_agents(cx);
        cx.observe(&computers, |s, _, cx| s.mark_dirty(cx)).detach();
        let cloud_machines = crate::features::cloud::global_machines(cx);
        cx.observe(&cloud_machines, |s, _, cx| {
            s.menu = None;
            s.customizing = None;
            if s.account_menu_open {
                s.load_account_billing(cx);
            }
            s.mark_dirty(cx);
        })
        .detach();
        let host_catalog = crate::features::hosts::global(cx);
        cx.observe(&host_catalog, |s, _, cx| s.mark_dirty(cx))
            .detach();
        let link = crate::features::hosts::host_link(cx);
        cx.observe(&link, |s, _, cx| s.mark_dirty(cx)).detach();
        let host_status_feed = crate::features::hosts::host_status_feed(cx);
        cx.observe(&host_status_feed, |s, _, cx| s.mark_dirty(cx))
            .detach();
        let chat_sessions = crate::features::cloud::global_chat_sessions(cx);
        cx.observe(&chat_sessions, |s, _, cx| s.mark_dirty(cx))
            .detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| {
            if !matches!(user_account::state(cx), UserAccountState::SignedIn { .. }) {
                s.account_menu_open = false;
                crate::features::cloud::global_chat_sessions(cx)
                    .update(cx, |idx, cx| idx.clear(cx));
            } else {
                s.ensure_cloud_loaded(cx);
            }
            s.mark_dirty(cx);
        })
        .detach();
        let templates = ui_templates::global(cx);
        cx.observe(&templates, |s, _, cx| s.mark_dirty(cx)).detach();
        let view = templates.read(cx).resolve(&preferences.read(cx).state);
        let sidebar = Self {
            dock: None,
            titlebar: Default::default(),
            overview: false,
            overview_chat_open: false,
            sessions,
            catalog,
            preferences,
            card_skin: ui_templates::official(),
            templates,
            view,
            opening_cloud: None,
            active_cloud_name: None,
            cloud_folded: HashMap::new(),
            remote_folded: HashMap::new(),
            local_folded: false,
            section_expanded: HashSet::new(),
            account_menu_open: false,
            account_billing: None,
            menu: None,
            customizing: None,
            renaming: None,
            list_state: ListState::new(0, ListAlignment::Top, px(200.)),
            layout: layout::SidebarLayout::default(),
            layout_dirty: true,
            folded_groups: HashSet::new(),
            history: None,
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

    pub(super) fn hide_computer_logo(&self, cx: &App) -> bool {
        self.preferences
            .read(cx)
            .state
            .experimental
            .left_sidebar_hide_computer_logo
    }

    pub(super) fn section_preview_cap(&self, cx: &App) -> bool {
        self.preferences
            .read(cx)
            .state
            .experimental
            .left_sidebar_section_preview_cap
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

    pub(in crate::app) fn show_card(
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
        let changed =
            self.drag.active.is_some() || self.drag.target.is_some() || self.drag.spring.is_some();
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
        let origin = if self.layout.mode.under_controls {
            frame_bounds.origin.y - px(edges::TOP)
        } else {
            frame_bounds.origin.y
        };
        scroll_y + f32::from(position.y - origin)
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

    fn remove_session_group(&mut self, space: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions
            .update(cx, |s, cx| s.remove_session_group(space, cx));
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
            Naming::Space(id) => s.rename_session_group(&id, &name, cx),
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

    pub(super) fn status_mark(mark: Mark, id: &str, size: f32) -> AnyElement {
        Self::styled_status_mark(mark, id, size, None)
    }

    fn styled_status_mark(mark: Mark, id: &str, size: f32, ink: Option<Rgba>) -> AnyElement {
        let kind = match mark {
            Mark::Running => SidebarStatusKind::Running,
            Mark::Waiting => SidebarStatusKind::Waiting,
            Mark::Failed => SidebarStatusKind::Failed,
            Mark::Unread => SidebarStatusKind::Unread,
        };
        SidebarStatusMark::new(kind, SharedString::from(format!("agent-sidebar-{id}")))
            .size(size)
            .when_some(ink, |s, c| s.ink(c))
            .into_any_element()
    }

    /// A file-tree action can only open the folder captured before switching views.
    pub(in crate::app) fn new_chat_in_folder(
        &mut self,
        device: &str,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sessions = self.sessions.read(cx);
        if sessions.selected_remote_folder(device).as_deref() == Some(folder) {
            self.new_remote_chat(device.to_owned(), window, cx);
        }
    }

    /// The Agent view follows the visible card or the focused computer rail.
    pub(in crate::app) fn new_chat_in_active_machine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self.sessions.read(cx).active_machine();
        match machine {
            Machine::Cloud(project_id) => self.new_cloud_chat(project_id, window, cx),
            Machine::Remote(device_id) => self.new_remote_chat(device_id, window, cx),
            Machine::Local => self.new_local_chat(window, cx),
        }
    }

    /// Opens a fresh blank chat page on `This Mac` (triggered by the heading's `+` action).
    pub(super) fn new_local_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.customizing = None;
        self.account_menu_open = false;
        self.local_folded = false;
        self.layout_dirty = true;
        if self.view.groups_by_path() {
            self.sessions.update(cx, |s, cx| {
                s.local_launcher_at(crate::platform::paths::home_dir(), window, cx)
            });
        } else {
            self.new_session(None, window, cx);
        }
    }

    /// Opens a fresh blank chat page on a Cloud Computer (triggered by the heading's `+` action).
    pub(super) fn new_cloud_chat(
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

    /// Opens a fresh remote Agent chat on another computer (triggered by the heading's `+` action).
    pub(super) fn new_remote_chat(
        &mut self,
        device_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.customizing = None;
        self.account_menu_open = false;
        self.remote_folded.insert(device_id.clone(), false);
        self.sessions.update(cx, |s, cx| {
            s.new_session_on(Machine::remote(device_id), None, window, cx);
        });
        self.mark_dirty(cx);
    }

    pub(super) fn sync_remote_sessions(&self, device_id: &str, cx: &mut Context<Self>) {
        cx.emit(AgentSidebarEvent::SyncRemoteSessions(device_id.to_owned()));
    }

    pub(super) fn is_remote_expanded(&self, s: &Sessions, device_id: &str) -> bool {
        if let Some(&folded) = self.remote_folded.get(device_id) {
            return !folded;
        }
        // Expand automatically when viewing this remote computer or when it has sessions.
        matches!(s.active_machine(), Machine::Remote(ref d) if d.eq_ignore_ascii_case(device_id))
            || !Self::machine_summary(s, &Machine::remote(device_id))
                .count
                .eq(&0)
    }

    fn toggle_remote_device_folded(
        &mut self,
        device_id: String,
        currently_expanded: bool,
        cx: &mut Context<Self>,
    ) {
        if !currently_expanded {
            self.sync_remote_sessions(&device_id, cx);
        }
        self.remote_folded.insert(device_id, currently_expanded);
        self.mark_dirty(cx);
    }

    pub(super) fn visible_rows(&self, s: &Sessions, place: &Place) -> Vec<Card> {
        let mut rows = s.listed_rows(place);
        if place.machine.is_remote() && place.machine == *s.context().machine() {
            rows.retain(|card| s.matches_scope(card));
        }
        rows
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

    pub(super) fn sync_cloud_sessions_if_needed(&self, project_id: &str, cx: &mut Context<Self>) {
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

    /// The required footer slot always keeps a top-level Settings button on the
    /// right — directly clickable whether signed in, signed out, or restoring —
    /// beside the account trigger (or Sign in row) on the left.
    fn render_account_footer(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        let account = user_account::state(cx);
        #[cfg(feature = "dev-capture")]
        let account = if crate::lab::billing_frame("account") {
            UserAccountState::SignedIn {
                email: "alex@example.com".into(),
            }
        } else {
            account
        };
        let sharing = crate::features::hosts::read_link(cx)
            .and_then(|link| link.sharing())
            .is_some_and(|status| status.screen_viewing);
        let compact = self.card_skin.visuals.components.sidebar.compact_account;
        let settings_group: SharedString = "agent-sidebar-settings-btn".into();
        let settings_hover_bg =
            theme::visuals::in_mode(t.dark, |v| theme::alpha(t.hover, v.tints.tree_hover));
        let settings_shortcut =
            crate::platform::conventions::Conventions::current().format_primary_shortcut(",");
        let settings_btn = div()
            .id("agent-sidebar-settings")
            .debug_selector(|| "agent-sidebar-settings".into())
            .group(settings_group.clone())
            .flex_shrink_0()
            .size(px(theme::control()))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .flex()
            .items_center()
            .justify_center()
            .aria_label(tr("shell.navigation.settings"))
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(settings_hover_bg))
            .tooltip(crate::ui::components::tooltip_with_shortcut(
                tr("shell.navigation.settings"),
                settings_shortcut,
            ))
            .on_click(cx.listener(|s, _, _, cx| {
                s.menu = None;
                s.account_menu_open = false;
                cx.emit(AgentSidebarEvent::OpenSettings(Page::General));
                cx.notify();
            }))
            .child(
                Icon::new("settings")
                    .with_size(px(visuals::sidebar().rail_icon))
                    .stroke(visuals::sidebar().footer_stroke)
                    .color(t.sidebar_text)
                    .group_hover_color(settings_group, t.text),
            );
        let inset = if compact && !sharing {
            visuals::spacing().normal
        } else {
            metric::SIDEBAR_ROW_LEFT_GAP
        };
        let left = match self.render_account_control(account, inset, t, cx) {
            Some(control) => div().flex_1().min_w_0().child(control),
            None => div().flex_1().min_w_0(),
        };
        let footer_row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(visuals::spacing().tight))
            .child(left)
            .child(settings_btn);
        v_flex()
            .id("agent-sidebar-account-footer")
            .debug_selector(|| "agent-sidebar-account-footer".into())
            .w_full()
            .flex_shrink_0()
            .px(px(inset))
            .py(px(visuals::spacing().inline))
            .when(sharing, |d| {
                d.child(
                    SidebarRow::new("agent-sidebar-stop-screen")
                        .variant(RowVariant::Nav)
                        .icon(Icon::new("monitor").small())
                        .label(tr("hosts.screen.stop"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            crate::features::hosts::host_link(cx)
                                .update(cx, |link, cx| link.set_screen_access("off", cx));
                        })),
                )
            })
            .when(compact && !sharing, |d| d.h(px(52.)).justify_center())
            .child(footer_row)
            .into_any_element()
    }

    fn render_account_control(
        &self,
        account: UserAccountState,
        inset: f32,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let compact = self.card_skin.visuals.components.sidebar.compact_account;
        let content: AnyElement = match account {
            UserAccountState::Unavailable => return None,
            UserAccountState::SignedOut => SidebarRow::new("agent-sidebar-sign-in")
                .debug_selector(|| "agent-sidebar-sign-in".into())
                .variant(RowVariant::Launcher)
                .when(compact, |button| {
                    button
                        .pl(px(visuals::spacing().normal))
                        .gap(px(visuals::spacing().normal))
                        .text_size(px(theme::ty().left.content - 0.5))
                        .text_color(t.sidebar_text)
                })
                .icon(
                    Icon::new("log-in")
                        .small()
                        .stroke(visuals::sidebar().footer_stroke),
                )
                .label(tr("cloud.auth.signIn"))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.menu = None;
                    cx.emit(AgentSidebarEvent::SignIn);
                }))
                .into_any_element(),
            UserAccountState::SignedIn { email } => {
                let display_label = crate::features::cloud::active_organization(cx)
                    .map(crate::features::cloud::machine_name)
                    .unwrap_or_else(|| {
                        if email.is_empty() {
                            tr("settings.sidebar.account").to_owned()
                        } else {
                            email.clone()
                        }
                    });
                let avatar = div()
                    .debug_selector(|| "agent-sidebar-account-avatar".into())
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
                    .when(compact, |button| {
                        button
                            .pl(px(self.machine_mark_left() - inset
                                + (ROW_MARK - metric::SIDEBAR_ICON_SLOT) / 2.))
                            .gap(px(
                                self.identity_gap() + (ROW_MARK - metric::SIDEBAR_ICON_SLOT) / 2.
                            ))
                            .text_size(px(visuals::conversation()
                                .map_or_else(|| theme::ty().left.content - 0.5, |ty| ty.content)))
                            .text_color(t.sidebar_text)
                    })
                    .leading(avatar)
                    .map(|row| {
                        if compact {
                            row.child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(visuals::spacing().tight))
                                    .child(
                                        div()
                                            .debug_selector(|| "agent-sidebar-account-name".into())
                                            .min_w_0()
                                            .truncate()
                                            .child(display_label),
                                    )
                                    .child(
                                        Icon::new("chevron-down")
                                            .with_size(px(visuals::sidebar().rail_icon))
                                            .stroke(visuals::sidebar().disclosure_stroke)
                                            .color(t.ink_tertiary()),
                                    ),
                            )
                        } else {
                            row.label(display_label)
                        }
                    });
                let host = cx.weak_entity();
                let open = self.account_menu_open;
                #[cfg(feature = "dev-capture")]
                let open = open || crate::lab::billing_frame("account");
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
                                    if *opened {
                                        s.load_account_billing(cx);
                                    } else {
                                        s.account_billing = None;
                                    }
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
                    let mut organizations = user_account::organization_items(cx, {
                        let host = host.clone();
                        move |_, cx| {
                            let _ = host.update(cx, |s, cx| {
                                s.account_menu_open = false;
                                cx.emit(AgentSidebarEvent::CreateOrganization);
                                cx.notify();
                            });
                        }
                    });
                    if let Some(active) = crate::features::cloud::active_organization(cx) {
                        let org = active.id.clone();
                        let host = host.clone();
                        organizations.push(
                            MenuItem::new(tr("home.menu.spaceSettings"))
                                .icon("settings")
                                .on_click(move |_, cx| {
                                    if crate::features::cloud::active_organization(cx)
                                        .is_some_and(|m| m.id == org)
                                    {
                                        let _ = host.update(cx, |s, cx| {
                                            s.account_menu_open = false;
                                            cx.emit(AgentSidebarEvent::OpenSettings(
                                                Page::SpaceSettings,
                                            ));
                                            cx.notify();
                                        });
                                    }
                                }),
                        );
                    }
                    let billing = self.account_billing_view(t, cx);
                    popover = popover.menu(move |mut menu, _, _| {
                        if billing.is_some() || !organizations.is_empty() {
                            menu = menu.w(px(280.));
                        }
                        user_account::fill_account_menu(
                            menu,
                            email,
                            muted,
                            billing,
                            organizations,
                            on_account,
                            on_settings,
                        )
                    });
                }
                popover.into_any_element()
            }
        };
        Some(content)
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
            MenuTarget::MoreComputers { hidden, retry } => {
                menu = self.computer_overflow_menu(menu, hidden, *retry, open.at, cx);
            }
            MenuTarget::AddComputer => {
                let cloud = this.clone();
                let settings = this.clone();
                menu = menu
                    .item(
                        MenuItem::new(tr("puppytwo.place.newCloudMachine"))
                            .selector("agent-sidebar-add-cloud")
                            .icon("plus")
                            .on_click(move |_, cx| {
                                let _ = cloud.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::NewCloudMachine);
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        MenuItem::new(tr("hosts.settings.add"))
                            .selector("agent-sidebar-add-personal")
                            .icon("monitor")
                            .on_click(move |_, cx| {
                                let _ = settings.update(cx, |s, cx| {
                                    s.menu = None;
                                    cx.emit(AgentSidebarEvent::AddComputer);
                                    cx.notify();
                                });
                            }),
                    );
                if let Some(catalog) = crate::features::hosts::current(cx) {
                    for peer in catalog.others().filter(|d| catalog.sidebar_hidden(&d.id)) {
                        let id = peer.id.clone();
                        let sidebar = this.clone();
                        let label = crate::localization::tf(
                            "hosts.settings.showNamed",
                            &[(
                                "host",
                                crate::localization::bidi_isolate(&catalog.device_label(peer))
                                    .into(),
                            )],
                        );
                        menu = menu.item(
                            MenuItem::new(label)
                                .icon("eye")
                                .selector("agent-sidebar-restore-computer")
                                .on_click(move |_, cx| {
                                    let _ = sidebar.update(cx, |s, cx| {
                                        s.menu = None;
                                        crate::features::hosts::global(cx).update(cx, |c, cx| {
                                            c.set_sidebar_hidden(&id, false, cx)
                                        });
                                        s.mark_dirty(cx);
                                    });
                                }),
                        );
                    }
                }
            }
            MenuTarget::Card(id) => {
                let card = s.library().card(id)?;
                let card_machine = card.machine.clone();
                let running = s.card_busy(card);
                let others: Vec<(String, String)> = s
                    .library()
                    .session_groups_of(&card.machine)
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
                        |s, _, cx, space| s.remove_session_group(space, cx),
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
                menu = menu.separator().item(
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
            MenuTarget::RemoteMachine(device_id) => {
                let muted = crate::features::hosts::read_status_feed(cx)
                    .is_some_and(|f| f.is_device_muted(device_id));
                let can_chat = self
                    .sessions
                    .read(cx)
                    .remote_chat_folder(device_id, cx)
                    .is_some();
                let mute_id = device_id.clone();
                let weak_mute = this.clone();
                menu = self.project_menu(menu, device_id, s, cx)?;
                let screen_id = device_id.clone();
                let screen_sidebar = this.clone();
                menu = menu.item(
                    MenuItem::new(tr("puppytwo.computer.openScreen"))
                        .selector("agent-sidebar-inspect-screen")
                        .icon("monitor")
                        .on_click(move |_, cx| {
                            let _ = screen_sidebar.update(cx, |sidebar, cx| {
                                sidebar.menu = None;
                                cx.emit(AgentSidebarEvent::InspectComputer {
                                    machine: Machine::Remote(screen_id.clone()),
                                    surface: InspectComputerSurface::Screen,
                                });
                                cx.notify();
                            });
                        }),
                );
                if can_chat {
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.sidebar.newChat"))
                            .selector("agent-sidebar-new-remote-chat")
                            .icon("plus")
                            .on_click(act(
                                |s, window, cx, id| s.new_remote_chat(id.to_owned(), window, cx),
                                device_id.clone(),
                            )),
                    );
                }
                let mute_label = if muted {
                    tr("hosts.agent.unmuteNotifications")
                } else {
                    tr("hosts.agent.muteNotifications")
                };
                menu = menu.separator().item(
                    MenuItem::new(mute_label)
                        .selector("agent-sidebar-toggle-remote-mute")
                        .icon(if muted { "bell" } else { "bell-off" })
                        .on_click(move |_, cx| {
                            let id = mute_id.clone();
                            let _ = weak_mute.update(cx, |s, cx| {
                                s.menu = None;
                                let feed = crate::features::hosts::host_status_feed(cx);
                                feed.update(cx, |f, cx| {
                                    f.toggle_device_muted(&id, cx);
                                });
                                s.mark_dirty(cx);
                            });
                        }),
                );
                let hide_id = device_id.clone();
                let sidebar = this.clone();
                let hidden = crate::features::hosts::current(cx)?.sidebar_hidden(device_id);
                menu = menu.item(
                    MenuItem::new(tr(if hidden {
                        "hosts.settings.show"
                    } else {
                        "hosts.settings.hide"
                    }))
                    .selector("agent-sidebar-hide-computer")
                    .icon(if hidden { "eye" } else { "eye-off" })
                    .on_click(move |_, cx| {
                        let _ = sidebar.update(cx, |s, cx| {
                            s.menu = None;
                            crate::features::hosts::global(cx)
                                .update(cx, |c, cx| c.set_sidebar_hidden(&hide_id, !hidden, cx));
                            s.mark_dirty(cx);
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
                let chat_id = project_id.clone();
                let delete_id = project_id.clone();
                let weak_inspect_files = this.clone();
                let weak_inspect_screen = this.clone();
                let weak_inspect_settings = this.clone();
                let weak_add_to_chat = this.clone();
                let weak_customize = this.clone();
                let weak_new_machine = this.clone();
                let weak_delete = this.clone();
                let screen_on = crate::features::flags::cloud_screen_enabled(&self.preferences, cx);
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
                                    });
                                    cx.notify();
                                });
                            }),
                    )
                    .item(add_to_chat_item(chat_id, weak_add_to_chat, cx))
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
        // Keep drop targets and drawn geometry on the same snapshot until drop.
        if self.drag.active.is_none() && !cx.has_active_drag() {
            let choice = &self
                .preferences
                .read(cx)
                .state
                .experimental
                .workbench_template;
            let next = self
                .templates
                .read(cx)
                .resolve(&self.preferences.read(cx).state);
            let skin = self.templates.read(cx).skin(choice.as_deref());
            if !std::sync::Arc::ptr_eq(&self.card_skin, &skin) && self.renaming.is_none() {
                self.layout_dirty |= self
                    .card_skin
                    .layout(po_ui_templates::surface::Region::ChatCard)
                    != skin.layout(po_ui_templates::surface::Region::ChatCard);
                self.card_skin = skin;
            }
            if next.arc_dock(&self.preferences.read(cx).state) {
                self.dock.get_or_insert_with(Default::default);
            } else {
                self.dock = None;
            }
            if !std::sync::Arc::ptr_eq(&self.view, &next) {
                if let Some(old) = &self.view.artwork
                    && !next
                        .artwork
                        .as_ref()
                        .is_some_and(|art| std::sync::Arc::ptr_eq(art, old))
                {
                    let _ = window.drop_image(old.image.clone());
                }
                self.view = next;
                self.layout_dirty = true;
            }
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
        });
        let s = self.sessions.read(cx);
        let menu = self.render_menu(s, cx);
        let history = self.render_group_history(window, cx);
        let customize_sheet = self.render_customize_sheet(cx);
        let scroll_frame = div()
            .id("agent-sidebar-scroll-frame")
            .debug_selector(|| "agent-sidebar-scroll-frame".into())
            .relative()
            .flex_1()
            .min_h_0()
            .on_drag_move::<CardDrag>(cx.listener(|s, e: &DragMoveEvent<CardDrag>, _, cx| {
                let card_id = e.drag(cx).card.clone();
                s.on_card_drag_move(&card_id, e.bounds, e.event.position, cx);
            }))
            .on_drag_move::<PaneDrag>(cx.listener(|s, e: &DragMoveEvent<PaneDrag>, window, cx| {
                let tab = e.drag(cx).tab;
                s.on_pane_drag_move(tab, e.bounds, e.event.position, window, cx);
            }))
            .on_drop(cx.listener(|s, drag: &CardDrag, _, cx| {
                s.handle_card_drop(drag, cx);
            }))
            .on_drop(cx.listener(|s, drag: &PaneDrag, window, cx| {
                s.handle_pane_drop(drag, window, cx);
            }))
            .child(self.scroll_surface(list_el, &t))
            .children(pinned)
            .child(crate::ui::scrollbar::vertical(
                "agent-sidebar-scrollbar",
                &self.list_state,
            ));

        let mut list_slot = Some(if let Some(dock) = &mut self.dock {
            let active = self.sessions.read(cx).active_machine();
            let offset = dock.offset(&self.layout.rail_machines, &active, window, cx);
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(scroll_frame.left(px(offset)))
                .into_any_element()
        } else {
            scroll_frame.into_any_element()
        });
        let body = if let Some(render) = self.card_skin.regions.sidebar {
            use po_ui_templates::sidebar::Kind;
            let rail = self.layout.mode.rail;
            let computers = if rail {
                Some(self.render_computer_rail(&t, cx))
            } else if self.dock.is_none() && self.view.layout.contains(Kind::ComputerGrid) {
                Some(self.render_computer_grid(&t, px(self.view.layout.gap_px as f32), cx))
            } else {
                None
            };
            let heading = self.view.machine_header.as_ref().map_or_else(
                || self.render_new_chat_row(&t, cx),
                |header| self.render_rail_list_header(&t, header, cx),
            );
            let mut ui = po_ui_templates::native::SidebarUi {
                inks: crate::features::ui_templates::inks(&t),
                rail,
                computers,
                heading: Some(heading),
                search: self.search_open.then(|| self.render_search(&t, cx)),
                list: list_slot.take(),
                account: Some(self.render_account_footer(&t, cx)),
            };
            let custom = render(&mut ui);
            Some(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .children(ui.search)
                    .child(custom)
                    .children(ui.list)
                    .children(ui.account)
                    .into_any_element(),
            )
        } else {
            self.render_template_node(&self.view.layout, &mut list_slot, &t, cx)
        };

        v_flex()
            .id("agent-sidebar")
            .debug_selector(|| "agent-sidebar".into())
            .relative()
            .size_full()
            .bg(self
                .view
                .layout
                .paint
                .background
                .map(rgba)
                .unwrap_or(t.sidebar))
            .text_color(t.sidebar_text)
            .children(self.render_wallpaper())
            .children(body)
            .when(self.dock.is_some(), |d| {
                d.child(self.render_computer_grid(&t, px(0.), cx))
                    .on_scroll_wheel(cx.listener(Self::on_dock_swipe))
            })
            .children(menu)
            .children(history)
            .children(customize_sheet)
    }
}

/// "Add to chat" on a Cloud Machine: each chat app this Cloud offers in a
/// submenu, so one press lands on that app's steps; the list of apps while
/// they are not known yet.
fn add_to_chat_item(project: String, weak: WeakEntity<AgentSidebar>, cx: &App) -> MenuItem {
    let platforms = crate::features::cloud::read_global_chat_sessions(cx)
        .map(|index| {
            index
                .platforms()
                .iter()
                .copied()
                .filter(|p| *p != crate::workspace::cloud::chat_apps::Platform::Slack)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let item = MenuItem::new(tr("native.chatApps.addToChat"))
        .selector("agent-sidebar-add-to-chat")
        .icon("message-circle");
    let open = move |weak: &WeakEntity<AgentSidebar>,
                     project: &str,
                     platform: Option<crate::workspace::cloud::chat_apps::Platform>,
                     cx: &mut App| {
        let _ = weak.update(cx, |s, cx| {
            s.menu = None;
            cx.emit(AgentSidebarEvent::AddToChat(project.to_owned(), platform));
            cx.notify();
        });
    };
    if platforms.is_empty() {
        return item.on_click(move |_, cx| open(&weak, &project, None, cx));
    }
    item.submenu(move |_, _| {
        Menu::new("agent-sidebar-add-to-chat-apps")
            .variant(MenuVariant::SidebarAction)
            .w(px(204.))
            .items(platforms.iter().map(|&platform| {
                let (weak, project) = (weak.clone(), project.clone());
                let (logo, fills) = crate::features::cloud::chat_platform_logo(platform);
                MenuItem::new(crate::features::cloud::chat_platform_name(platform))
                    .selector(format!("agent-sidebar-add-to-chat:{}", platform.wire()))
                    .icon_element(
                        img(logo)
                            .size(px(if fills { 14. } else { 13. }))
                            .flex_none(),
                    )
                    .on_click(move |_, cx| open(&weak, &project, Some(platform), cx))
            }))
    })
}

/// Column wrapper placing [`AgentSidebar`] in the start pane (with optional
/// headerless top drag strip).
#[derive(IntoElement)]
pub(in crate::app) struct AgentSidebarColumn {
    header: Option<AnyElement>,
    visible_width: f32,
    sidebar: Entity<AgentSidebar>,
}
impl AgentSidebarColumn {
    pub fn new(sidebar: Entity<AgentSidebar>) -> Self {
        Self {
            header: None,
            visible_width: 0.,
            sidebar,
        }
    }
    pub fn header(mut self, header: Option<AnyElement>, visible_width: f32) -> Self {
        self.header = header;
        self.visible_width = visible_width;
        self
    }
}
impl RenderOnce for AgentSidebarColumn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // During a resize the cached plane can be wider than the visible pane.
        // Rebuild only when a whole button fits or drops out, in the same frame.
        let sidebar = self.sidebar.read(cx);
        let slots = (self.header.is_some()
            && sidebar
                .templates
                .read(cx)
                .uses_default_grid(&sidebar.preferences.read(cx).state))
        .then(|| rail::TitlebarSlots::new(self.visible_width));
        let changed = sidebar.titlebar.replace(slots) != slots;
        let header = self.header.filter(|_| slots.is_none());
        let has_header = header.is_some();
        v_flex()
            .size_full()
            .bg(cx.palette().sidebar)
            .when_some(header, |d, header| {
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
                    .child(if changed {
                        self.sidebar.into_any_element()
                    } else {
                        self.sidebar.cached(fill()).into_any_element()
                    }),
            )
    }
}
