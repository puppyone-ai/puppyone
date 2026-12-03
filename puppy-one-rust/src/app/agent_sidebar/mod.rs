//! Puppy Two's left sidebar, laid out like a terminal's session list: each
//! computer (This Mac, then each Cloud Machine) heads its Spaces — groups
//! the user makes, names and fills — and its loose cards. A computer is set
//! as a quiet heading and the cards as the rows, so the cards lead: the
//! computer in use opens, the others fold to their heading and the most
//! pressing mark among their cards. A card is a workspace: clicked, it shows its
//! sessions side by side on the right, each under a name bar. Cards are
//! dragged to rearrange them, filed into a Space or taken out of it, dropped
//! on the panes to bring their sessions in, and archived instead of closed;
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
use super::sessions::{Archived, Card, Machine, Mark, Place, Sessions, Space};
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
        agent_brand_mark::{LauncherIdentity, tile_glyph_at},
        appearance::ActiveAppearance,
        components::{
            AnchoredMenu, Icon, MachineMarkSize, Menu, MenuItem, MenuVariant, PopoverMenu,
            ProductIcon, RowActionButton, RowVariant, SidebarRow, Spinner,
        },
        form_input::{InputEvent, TextInput},
    },
    workspace::cloud::{catalog::CloudEntry, machines::CloudMachine},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Selectable as _, h_flex, v_flex},
    component::Sizable as _,
};
use std::collections::HashSet;

/// What Puppy Two's Agent sidebar asks of the window shell.
pub(in crate::app) enum AgentSidebarEvent {
    /// Opens a hosted Cloud Project from the sidebar (optionally starting a
    /// fresh hosted Team Channel once inside).
    OpenCloudProject { project_id: String, new_chat: bool },
    /// Retries loading the shared Cloud Project catalog after a failure.
    RefreshCloudCatalog,
    /// Opens the shared Sign-In dialog from the sidebar's account footer.
    SignIn,
    /// Opens a Settings page (Account or General) from the sidebar's account menu.
    OpenSettings(Page),
}
impl EventEmitter<AgentSidebarEvent> for AgentSidebar {}

/// A tile's edge.
const HAIRLINE: f32 = 0.5;
/// A card's tile: the largest mark in the list, so the cards lead.
const CARD_TILE: f32 = 20.;
/// A computer heading: shorter than a card's row, its mark smaller than a
/// card's tile.
const HEADING_HEIGHT: f32 = 28.;
const HEADING_GLYPH: f32 = 14.;
/// The mark's size on a row's tile.
const TILE_GLYPH: f32 = 14.;
/// How far each tile behind a card's top one peeks out above it, and how
/// much narrower it is on each side.
const STACK_STEP: f32 = 3.;
const STACK_INSET: f32 = 2.;

/// What a card's, Space's, or Cloud Machine's menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum MenuTarget {
    Card(String),
    Space(String),
    CloudMachine(String),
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
    sessions: Entity<Sessions>,
    catalog: Entity<CloudCatalog>,
    preferences: Entity<PreferencesStore>,
    /// Cloud Project id currently opening in this window (if any).
    opening_cloud: Option<String>,
    /// Fallback display name for an active hosted Cloud Project not yet in `catalog`.
    active_cloud_name: Option<String>,
    /// Cloud Project ids whose nested channel list is collapsed by the user.
    collapsed_cloud: HashSet<String>,
    /// Whether the user folded This Mac's block.
    local_folded: bool,
    /// Whether the shared bottom Account popover menu is open.
    account_menu_open: bool,
    menu: Option<SidebarMenu>,
    renaming: Option<(Naming, Entity<TextInput>)>,
    archived_open: bool,
    scroll: ScrollHandle,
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
        cx.observe(&sessions, |_, _, cx| cx.notify()).detach();
        cx.observe(&catalog, |_, _, cx| cx.notify()).detach();
        cx.observe(&preferences, |s, _, cx| {
            s.ensure_cloud_loaded(cx);
            cx.notify();
        })
        .detach();
        let cloud_machines = crate::features::cloud::global_machines(cx);
        cx.observe(&cloud_machines, |_, _, cx| cx.notify()).detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| {
            if !matches!(user_account::state(cx), UserAccountState::SignedIn { .. }) {
                s.account_menu_open = false;
            } else {
                s.ensure_cloud_loaded(cx);
            }
            cx.notify();
        })
        .detach();
        let sidebar = Self {
            sessions,
            catalog,
            preferences,
            opening_cloud: None,
            active_cloud_name: None,
            collapsed_cloud: HashSet::new(),
            local_folded: false,
            account_menu_open: false,
            menu: None,
            renaming: None,
            archived_open: false,
            scroll: ScrollHandle::new(),
            #[cfg(feature = "dev-capture")]
            lab_cloud: None,
        };
        sidebar.ensure_cloud_loaded(cx);
        sidebar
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
            cx.notify();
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
        card: Option<&str>,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sessions
            .update(cx, |s, cx| s.drop_pane(tab, card, place, window, cx));
    }

    fn move_card(&mut self, id: &str, place: Place, before: Option<&str>, cx: &mut Context<Self>) {
        self.sessions
            .update(cx, |s, cx| s.move_card(id, place, before, cx));
    }

    fn close_terminal(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.close_terminal(chat, cx));
    }

    fn archive_card(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.archive_card(id, cx));
    }

    fn archive_space(&mut self, space: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions.update(cx, |s, cx| s.archive_space(space, cx));
    }

    fn restore(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions
            .update(cx, |s, cx| s.restore(index, window, cx));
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
        cx.notify();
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
        cx.notify();
    }

    fn open_menu(&mut self, target: MenuTarget, at: Point<Pixels>, cx: &mut Context<Self>) {
        let same = self.menu.as_ref().is_some_and(|m| m.target == target);
        self.menu = (!same).then_some(SidebarMenu { target, at });
        cx.notify();
    }

    // ------------------------------------------------------------ drawing

    fn status_mark(mark: Mark, id: &str, t: &Theme) -> AnyElement {
        match mark {
            Mark::Waiting => dot(7., t.accent).into_any_element(),
            Mark::Failed => dot(7., t.danger).into_any_element(),
            Mark::Unread => dot(6., t.text).into_any_element(),
            Mark::Running => Spinner::new(
                SharedString::from(format!("agent-sidebar-running-{id}")),
                theme::alpha(t.muted, 0.35),
                t.text,
            )
            .into_any_element(),
        }
    }

    /// A card's mark: its session's tile; for a card of several, a stack
    /// of tiles, as cards on a desk: the session focused there last (else
    /// the first) on top at full size, the edges of one or two more peeking
    /// out above it. The mark stays legible and the stack says there are
    /// more; every row's name starts at the same place.
    fn card_mark(s: &Sessions, card: &Card, t: &Theme, cx: &App) -> AnyElement {
        let front = s.focused(card).or(card.sessions.first());
        let mark = if front.is_some_and(|c| c.shared) {
            Self::tile(t)
                .items_center()
                .justify_center()
                .child(
                    Icon::new("users")
                        .with_size(px(12.))
                        .stroke(1.8)
                        .color(t.muted),
                )
        } else {
            Self::row_mark(front.and_then(|c| s.icon_key(c, cx)).as_deref(), t)
        };
        let behind = card.sessions.len().saturating_sub(1).min(2);
        if behind == 0 {
            return mark.into_any_element();
        }
        // The farthest first, so each nearer tile covers the one behind.
        let peeking = (1..=behind).rev().map(|depth| {
            let depth = depth as f32;
            // A step fainter the farther back, filled so its edge reads.
            Self::tile(t)
                .absolute()
                .top(px(-STACK_STEP * depth))
                .left(px(STACK_INSET * depth))
                .w(px(CARD_TILE - 2. * STACK_INSET * depth))
                .bg(theme::alpha(t.text, 0.22 - 0.08 * depth))
        });
        div()
            .relative()
            .size(px(CARD_TILE))
            .flex_shrink_0()
            .children(peeking)
            .child(mark.absolute().top_0().left_0())
            .into_any_element()
    }

    /// The tile under a row's mark: the sidebar's own ground, a hairline
    /// edge.
    fn tile(t: &Theme) -> Div {
        div()
            .size(px(CARD_TILE))
            .flex_shrink_0()
            .flex()
            .overflow_hidden()
            .rounded(px(5.))
            .bg(t.sidebar)
            .border(px(HAIRLINE))
            .border_color(t.border)
    }

    /// A row's mark: its Agent's glyph filling the tile, so the marks read
    /// as one quiet set and the names lead.
    fn row_mark(key: Option<&str>, t: &Theme) -> Div {
        let glyph = match key {
            Some(key) => tile_glyph_at(LauncherIdentity::brand(key), TILE_GLYPH, t.dark, t.muted),
            None => Icon::new("message-square")
                .with_size(px(TILE_GLYPH))
                .stroke(1.7)
                .color(t.muted)
                .into_any_element(),
        };
        Self::tile(t).items_center().justify_center().child(glyph)
    }

    fn render_row(
        &self,
        s: &Sessions,
        card: &Card,
        place: &Place,
        index: usize,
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
        let menu_open = self
            .menu
            .as_ref()
            .is_some_and(|m| m.target == MenuTarget::Card(id.clone()));
        let renaming = self
            .renaming
            .as_ref()
            .filter(|(n, _)| *n == Naming::Card(id.clone()))
            .map(|(_, input)| input.clone());
        let selector = format!("agent-sidebar-row-{index}");
        let drag = CardDrag {
            card: id.clone(),
            title: title.clone(),
            icon: card.sessions.first().and_then(|c| s.icon_key(c, cx)),
            grab: Point::default(),
        };
        let (click, menu_id, right_id, drop_id, pane_id) =
            (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let (drop_place, pane_place) = (place.clone(), place.clone());
        let mut row = SidebarRow::new(SharedString::from(format!("agent-sidebar-card-{id}")))
            .debug_selector(move || selector.clone())
            .variant(RowVariant::Nav)
            .selected(shown)
            .open(menu_open)
            .leading(div().mr(px(3.)).child(Self::card_mark(s, card, t, cx)))
            .text_color(if draft { t.subtle } else { t.sidebar_text })
            .on_click(cx.listener(move |s, _, window, cx| s.show_card(&click, None, window, cx)))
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
            })
            .drag_over::<CardDrag>({
                let hover = t.hover;
                move |style, _, _, _| style.bg(hover)
            })
            .drag_over::<PaneDrag>({
                let hover = theme::alpha(t.accent, 0.16);
                move |style, _, _, _| style.bg(hover)
            })
            .on_drop(cx.listener(move |s, drag: &CardDrag, _, cx| {
                s.move_card(&drag.card, drop_place.clone(), Some(&drop_id), cx);
            }))
            .on_drop(cx.listener(move |s, drag: &PaneDrag, window, cx| {
                s.drop_pane(drag.tab, Some(&pane_id), pane_place.clone(), window, cx);
            }));
        row = match renaming {
            Some(input) => row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(input),
            ),
            None => row.label(title),
        };
        // The status sits after the name, in the row's flow: the name
        // truncates before it, and the hover actions push it aside.
        if let Some(mark) = s.card_mark(card) {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::status_mark(mark, &id, t)),
            );
        }
        if !draft {
            row = row.action(
                RowActionButton::more(SharedString::from(format!("agent-sidebar-more-{id}")))
                    .label(tr("puppytwo.sidebar.more"))
                    .open(menu_open)
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.open_menu(MenuTarget::Card(menu_id.clone()), e.position(), cx);
                    })),
            );
        }
        row.into_any_element()
    }

    fn return_to_local(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.account_menu_open = false;
        let local_card = {
            let s = self.sessions.read(cx);
            s.shown()
                .filter(|id| {
                    s.library()
                        .card(id)
                        .is_some_and(|c| !c.is_draft() && c.machine == Machine::Local)
                })
                .map(str::to_owned)
        };
        self.local_folded = false;
        match local_card {
            Some(id) => self.show_card(&id, None, window, cx),
            None => self.new_session(None, window, cx),
        }
    }

    /// A computer's heading, the list's outer group. It is set as a
    /// heading, not a row: the meta size, semibold and grey, a mark smaller
    /// than a card's tile, no fill. So the cards under it lead. Its status
    /// gives way to its actions on hover.
    fn machine_heading(
        key: &str,
        mark: AnyElement,
        name: SharedString,
        status: Option<AnyElement>,
        actions: Vec<AnyElement>,
        t: &Theme,
    ) -> Stateful<Div> {
        let group = SharedString::from(format!("agent-sidebar-machine-{key}"));
        let has_actions = !actions.is_empty();
        let hover_text = t.text;
        h_flex()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .h(px(HEADING_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + 2.))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(7.))
            .items_center()
            .text_size(px(theme::ty().left.meta))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::mix(t.muted, t.subtle, 0.6))
            .hover(move |s| s.text_color(hover_text))
            .child(
                div()
                    .size(px(HEADING_GLYPH))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark),
            )
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(status.map(|status| {
                div()
                    .flex_shrink_0()
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(has_actions, |d| {
                        d.group_hover(group.clone(), |s| s.invisible())
                    })
                    .child(status)
            }))
            .when(has_actions, |d| {
                d.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(2.))
                        .items_center()
                        .gap(px(metric::TREE_ROW_ACTION_GAP))
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .children(actions),
                )
            })
    }

    /// The most pressing mark among `machine`'s listed cards: what its
    /// heading shows while its block is folded.
    fn machine_status(s: &Sessions, machine: &Machine) -> Option<Mark> {
        s.library()
            .cards
            .iter()
            .filter(|c| &c.machine == machine && s.listed(c))
            .filter_map(|c| s.card_mark(c))
            .max()
    }

    /// This Mac's block: its heading, then its Spaces and loose cards unless
    /// folded. Hovering the heading offers a new Space. While a hosted Cloud
    /// Project is active, clicking the heading returns to local work;
    /// otherwise it folds the block.
    fn render_local_block(
        &self,
        s: &Sessions,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (AnyElement, bool) {
        let machine = Machine::Local;
        let hosted = s.hosted_open(cx);
        let expanded = !self.local_folded;
        let status = (!expanded)
            .then(|| Self::machine_status(s, &machine))
            .flatten()
            .map(|mark| Self::status_mark(mark, "machine-local", t));
        let new_space = RowActionButton::new(
            "agent-sidebar-new-space",
            Icon::new("plus").small().stroke(1.8),
        )
        .label(tr("puppytwo.sidebar.newSpace"))
        .on_click(cx.listener(|s, _, window, cx| {
            cx.stop_propagation();
            s.new_space(Machine::Local, None, window, cx);
        }))
        .into_any_element();
        let mark = Icon::product(ProductIcon::Local)
            .with_size(px(HEADING_GLYPH))
            .stroke(1.8)
            .color(t.muted)
            .into_any_element();
        let heading = Self::machine_heading(
            "local",
            mark,
            super::agent_bench::this_machine_label().into(),
            status,
            vec![new_space],
            t,
        )
        .debug_selector(|| "agent-sidebar-machine".into())
        .cursor(theme::clickable_cursor())
        .on_click(cx.listener(move |s, _, window, cx| {
            if hosted {
                s.return_to_local(window, cx);
            } else {
                s.local_folded = !s.local_folded;
                cx.notify();
            }
        }));
        let mut block = v_flex().w_full().child(heading);
        let first = *index;
        let mut shows = false;
        if expanded {
            let spaces: Vec<Space> = s.library().spaces_of(&machine).cloned().collect();
            for space in &spaces {
                block = block.child(self.render_space(s, space, index, t, cx));
            }
            let loose = Place::loose(machine);
            let cards = s.listed_rows(&loose);
            if !spaces.is_empty() {
                block = block.child(self.render_heading(
                    "chats",
                    tr("puppytwo.sidebar.chats").into(),
                    loose.clone(),
                    Vec::new(),
                    t,
                    cx,
                ));
            }
            for card in &cards {
                block = block.child(self.render_row(s, card, &loose, *index, t, cx));
                *index += 1;
            }
            shows |= !spaces.is_empty();
        }
        // Open, for the hairlines between computers, when it shows a row.
        (block.into_any_element(), shows || *index > first)
    }

    /// A quiet heading (a Space's name, or "Chats"): a card dropped on it
    /// goes first in its place; a pane dropped on it becomes a card there.
    fn render_heading(
        &self,
        key: &str,
        name: SharedString,
        place: Place,
        actions: Vec<AnyElement>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let group = SharedString::from(format!("agent-sidebar-heading-{key}"));
        let renaming = place
            .space
            .as_ref()
            .and_then(|s| {
                self.renaming
                    .as_ref()
                    .filter(|(n, _)| *n == Naming::Space(s.clone()))
            })
            .map(|(_, input)| input.clone());
        let label: AnyElement = match renaming {
            Some(input) => div()
                .flex_1()
                .min_w_0()
                .text_size(px(theme::ty().left.content))
                .text_color(t.text)
                .child(input)
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(name)
                .into_any_element(),
        };
        let selector = format!("agent-sidebar-heading-{key}");
        let pane_place = place.clone();
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .mt(px(6.))
            .h(px(26.))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(2.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.subtle)
            .drag_over::<CardDrag>({
                let hover = t.hover;
                move |style, _, _, _| style.bg(hover)
            })
            .drag_over::<PaneDrag>({
                let hover = t.hover;
                move |style, _, _, _| style.bg(hover)
            })
            .on_drop(cx.listener(move |s, drag: &CardDrag, _, cx| {
                s.move_card(&drag.card, place.clone(), None, cx);
            }))
            .on_drop(cx.listener(move |s, drag: &PaneDrag, window, cx| {
                s.drop_pane(drag.tab, None, pane_place.clone(), window, cx);
            }))
            .child(label)
            .child(
                h_flex()
                    .gap(px(metric::TREE_ROW_ACTION_GAP))
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .children(actions),
            )
            .into_any_element()
    }

    fn render_space(
        &self,
        s: &Sessions,
        space: &Space,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let place = Place {
            machine: space.machine.clone(),
            space: Some(space.id.clone()),
        };
        let (new_in, menu_for) = (space.id.clone(), space.id.clone());
        let actions = vec![
            RowActionButton::new(
                SharedString::from(format!("agent-sidebar-space-new-{}", space.id)),
                Icon::new("plus").small().stroke(1.8),
            )
            .label(tr("puppytwo.sidebar.newChatHere"))
            .on_click(cx.listener(move |s, _, window, cx| {
                cx.stop_propagation();
                s.new_session(Some(new_in.clone()), window, cx);
            }))
            .into_any_element(),
            RowActionButton::more(SharedString::from(format!(
                "agent-sidebar-space-more-{}",
                space.id
            )))
            .label(tr("puppytwo.sidebar.more"))
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::Space(menu_for.clone()), e.position(), cx);
            }))
            .into_any_element(),
        ];
        let right_click = space.id.clone();
        let heading = div()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(MenuTarget::Space(right_click.clone()), e.position, cx);
                }),
            )
            .child(self.render_heading(
                &space.id,
                space.name.clone().into(),
                place.clone(),
                actions,
                t,
                cx,
            ));
        let cards = s.listed_rows(&place);
        let mut block = v_flex().w_full().child(heading);
        if cards.is_empty() {
            let (drop_place, pane_place) = (place.clone(), place.clone());
            block = block.child(
                div()
                    .id(SharedString::from(format!(
                        "agent-sidebar-space-empty-{}",
                        space.id
                    )))
                    .h(px(28.))
                    .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT
                        + metric::SIDEBAR_ICON_SLOT
                        + 8.))
                    .flex()
                    .items_center()
                    .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(theme::alpha(t.subtle, 0.8))
                    .drag_over::<CardDrag>({
                        let hover = t.hover;
                        move |style, _, _, _| style.bg(hover)
                    })
                    .drag_over::<PaneDrag>({
                        let hover = t.hover;
                        move |style, _, _, _| style.bg(hover)
                    })
                    .on_drop(cx.listener(move |s, drag: &CardDrag, _, cx| {
                        s.move_card(&drag.card, drop_place.clone(), None, cx);
                    }))
                    .on_drop(cx.listener(move |s, drag: &PaneDrag, window, cx| {
                        s.drop_pane(drag.tab, None, pane_place.clone(), window, cx);
                    }))
                    .child(tr("puppytwo.sidebar.dropHere")),
            );
        }
        for card in &cards {
            block = block.child(self.render_row(s, card, &place, *index, t, cx));
            *index += 1;
        }
        block.into_any_element()
    }

    fn render_archived(&self, s: &Sessions, t: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        if s.library().archived.is_empty() {
            return None;
        }
        let open = self.archived_open;
        let toggle = SidebarRow::new("agent-sidebar-archived")
            .debug_selector(|| "agent-sidebar-archived".into())
            .variant(RowVariant::Launcher)
            .open(open)
            .icon(Icon::new("archive").small().stroke(1.7))
            .label(tr("puppytwo.sidebar.archived"))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::ty().left.meta))
                    .child(s.library().archived.len().to_string()),
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.archived_open = !s.archived_open;
                cx.notify();
            }));
        let mut list = v_flex().w_full();
        if open {
            for (index, entry) in s.library().archived.iter().enumerate() {
                let (mark, title, detail) = match entry {
                    Archived::Card { card } => (
                        Self::card_mark(s, card, t, cx),
                        card.title().unwrap_or_default().to_owned(),
                        (card.sessions.len() > 1).then(|| {
                            tf(
                                "puppytwo.sidebar.cardChats",
                                &[("count", Arg::Number(card.sessions.len() as i64))],
                            )
                        }),
                    ),
                    Archived::Space { space, cards, .. } => (
                        Icon::new("layers")
                            .small()
                            .stroke(1.7)
                            .color(t.muted)
                            .into_any_element(),
                        space.name.clone(),
                        Some(tf(
                            "puppytwo.sidebar.spaceChats",
                            &[(
                                "count",
                                Arg::Number(
                                    cards.iter().map(|c| c.sessions.len()).sum::<usize>() as i64
                                ),
                            )],
                        )),
                    ),
                };
                list = list.child(
                    SidebarRow::new(SharedString::from(format!(
                        "agent-sidebar-archived-{index}"
                    )))
                    .debug_selector(move || format!("agent-sidebar-archived-{index}"))
                    .variant(RowVariant::Nav)
                    .dimmed(true)
                    .leading(mark)
                    .label(title)
                    .children(detail.map(|d| {
                        div()
                            .flex_shrink_0()
                            .text_size(px(theme::ty().left.meta))
                            .text_color(t.subtle)
                            .child(d)
                    }))
                    .action(
                        RowActionButton::new(
                            SharedString::from(format!("agent-sidebar-restore-{index}")),
                            Icon::new("rotate-ccw").small().stroke(1.8),
                        )
                        .label(tr("puppytwo.sidebar.restore"))
                        .on_click(cx.listener(move |s, _, window, cx| {
                            cx.stop_propagation();
                            s.restore(index, window, cx);
                        })),
                    )
                    .on_click(cx.listener(move |s, _, window, cx| s.restore(index, window, cx))),
                );
            }
        }
        Some(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .px(px(metric::SIDEBAR_ROW_LEFT_GAP))
                .py(px(4.))
                .child(list)
                .child(toggle)
                .into_any_element(),
        )
    }

    fn open_cloud_project(
        &mut self,
        project_id: String,
        new_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.account_menu_open = false;
        self.collapsed_cloud.remove(&project_id);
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
        cx.notify();
    }

    fn toggle_cloud_project_collapsed(&mut self, project_id: String, cx: &mut Context<Self>) {
        if !self.collapsed_cloud.remove(&project_id) {
            self.collapsed_cloud.insert(project_id);
        }
        cx.notify();
    }

    /// One Cloud Machine (`CloudEntry`), a peer of This Mac: its heading,
    /// wearing its owning Org's livery, then its Spaces and loose cards. The
    /// machine in use (or holding the card shown) opens; the others fold to
    /// their heading and its status. Clicking a folded machine switches to
    /// it; clicking the open one folds it.
    #[allow(clippy::too_many_arguments)]
    fn render_cloud_machine_block(
        &self,
        s: &Sessions,
        entry: &CloudEntry,
        owning_org: Option<&CloudMachine>,
        active_hosted: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (AnyElement, bool) {
        let is_active = active_hosted == Some(entry.id.as_str());
        let is_live = s.is_cloud_live(&entry.id, cx);
        let is_connecting = !is_live
            && (self.opening_cloud.as_deref() == Some(entry.id.as_str())
                || matches!(
                    s.cloud_state(&entry.id, cx),
                    CloudConnectionState::Connecting { .. }
                ));
        let machine_id = Machine::Cloud(entry.id.clone());
        let holds_shown = s
            .shown()
            .and_then(|id| s.library().card(id))
            .is_some_and(|card| card.machine == machine_id);
        let expanded = (is_active || holds_shown) && !self.collapsed_cloud.contains(&entry.id);
        let folded_mark = (!expanded)
            .then(|| Self::machine_status(s, &machine_id))
            .flatten();
        let status: Option<AnyElement> = if is_connecting {
            Some(
                Spinner::new(
                    SharedString::from(format!("agent-sidebar-cloud-opening-{}", entry.id)),
                    theme::alpha(t.muted, 0.35),
                    t.text,
                )
                .into_any_element(),
            )
        } else if let Some(mark) = folded_mark {
            Some(Self::status_mark(mark, &format!("machine-{}", entry.id), t))
        } else {
            is_live.then(|| dot(6., t.success).into_any_element())
        };
        let new_chat_id = entry.id.clone();
        let new_chat = RowActionButton::new(
            SharedString::from(format!("agent-sidebar-cloud-new-{}", entry.id)),
            Icon::new("plus").small().stroke(1.8),
        )
        .label(tr("cloud.agent.sidebar.newTeamChat"))
        .on_click(cx.listener(move |s, _, window, cx| {
            cx.stop_propagation();
            s.open_cloud_project(new_chat_id.clone(), true, window, cx);
        }))
        .into_any_element();
        let mark: AnyElement = match owning_org {
            Some(org) => crate::features::cloud::machine_mark(org)
                .size(MachineMarkSize::Compact)
                .into_any_element(),
            None => Icon::product(ProductIcon::Cloud)
                .with_size(px(HEADING_GLYPH))
                .stroke(1.8)
                .color(if is_active { t.brand_blue } else { t.muted })
                .into_any_element(),
        };
        let selector = format!("agent-sidebar-cloud-project-{}", entry.id);
        let (click_id, right_id) = (entry.id.clone(), entry.id.clone());
        let heading = Self::machine_heading(
            &entry.id,
            mark,
            entry.name.clone().into(),
            status,
            vec![new_chat],
            t,
        )
        .debug_selector(move || selector.clone())
        .cursor(theme::clickable_cursor())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::CloudMachine(right_id.clone()), e.position, cx);
            }),
        )
        .on_click(cx.listener(move |s, _, window, cx| {
            if is_active {
                s.toggle_cloud_project_collapsed(click_id.clone(), cx);
            } else {
                s.open_cloud_project(click_id.clone(), false, window, cx);
            }
        }));
        let mut block = v_flex().w_full().child(heading);
        let first = *index;
        let mut shows = false;
        if expanded {
            let spaces: Vec<Space> = s.library().spaces_of(&machine_id).cloned().collect();
            shows = !spaces.is_empty();
            for space in &spaces {
                block = block.child(self.render_space(s, space, index, t, cx));
            }
            let loose = Place::loose(machine_id);
            let loose_cards = s.listed_rows(&loose);
            if !spaces.is_empty() && !loose_cards.is_empty() {
                block = block.child(self.render_heading(
                    &format!("cloud-chats-{}", entry.id),
                    tr("puppytwo.sidebar.chats").into(),
                    loose.clone(),
                    Vec::new(),
                    t,
                    cx,
                ));
            }
            for card in &loose_cards {
                block = block.child(self.render_row(s, card, &loose, *index, t, cx));
                *index += 1;
            }
        }
        (block.into_any_element(), shows || *index > first)
    }

    /// Every Cloud Machine's block (see [`Self::render_cloud_machine_block`]),
    /// or one heading saying the list is loading or failed. Personal/Team Org
    /// is ownership and livery, never a tier of its own.
    fn render_cloud_machines(
        &self,
        s: &Sessions,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<(AnyElement, bool)> {
        #[cfg(feature = "dev-capture")]
        if let Some((entries, active)) = &self.lab_cloud {
            return self.cloud_blocks(s, entries, Some(active), index, t, cx);
        }
        let cloud_on = crate::features::flags::cloud_enabled(&self.preferences, cx);
        let signed_in = matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
        let active_hosted = s.hosted_project(cx);
        if !(cloud_on && signed_in) && active_hosted.is_none() {
            return Vec::new();
        }
        let catalog = self.catalog.read(cx);
        let mut entries: Vec<CloudEntry> = match &catalog.state {
            CatalogState::Ready(list) => list.clone(),
            _ => Vec::new(),
        };
        entries.sort_by(|a, b| {
            let at = catalog.activity.get(&a.id).copied().or(a.updated);
            let bt = catalog.activity.get(&b.id).copied().or(b.updated);
            bt.cmp(&at).then_with(|| a.name.cmp(&b.name))
        });
        if let Some(active_id) = &active_hosted
            && !entries.iter().any(|e| &e.id == active_id)
        {
            let name = self
                .active_cloud_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
            entries.insert(
                0,
                CloudEntry {
                    id: active_id.clone(),
                    name,
                    org: None,
                    updated: None,
                    can_rename: false,
                    can_delete: false,
                },
            );
        }
        let cloud_mark = || {
            Icon::product(ProductIcon::Cloud)
                .with_size(px(HEADING_GLYPH))
                .stroke(1.8)
                .color(t.muted)
                .into_any_element()
        };
        if entries.is_empty() {
            let heading = match &catalog.state {
                CatalogState::Loading => Self::machine_heading(
                    "cloud-loading",
                    cloud_mark(),
                    tr("cloud.home.loading").into(),
                    Some(
                        Spinner::new(
                            "agent-sidebar-cloud-loading-spinner",
                            theme::alpha(t.muted, 0.35),
                            t.muted,
                        )
                        .into_any_element(),
                    ),
                    Vec::new(),
                    t,
                )
                .debug_selector(|| "agent-sidebar-cloud-loading".into()),
                CatalogState::Failed => Self::machine_heading(
                    "cloud-retry",
                    cloud_mark(),
                    format!(
                        "{} · {}",
                        tr("cloud.home.location.cloud"),
                        tr("common.action.retry")
                    )
                    .into(),
                    None,
                    Vec::new(),
                    t,
                )
                .debug_selector(|| "agent-sidebar-cloud-retry".into())
                .cursor(theme::clickable_cursor())
                .on_click(cx.listener(|s, _, _, cx| {
                    s.menu = None;
                    cx.emit(AgentSidebarEvent::RefreshCloudCatalog);
                })),
                CatalogState::Idle | CatalogState::Ready(_) => return Vec::new(),
            };
            return vec![(heading.into_any_element(), false)];
        }
        self.cloud_blocks(s, &entries, active_hosted.as_deref(), index, t, cx)
    }

    fn cloud_blocks(
        &self,
        s: &Sessions,
        entries: &[CloudEntry],
        active_hosted: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<(AnyElement, bool)> {
        let cloud_orgs: Vec<CloudMachine> = crate::features::cloud::global_machines_read(cx)
            .map(|m| m.machines().to_vec())
            .unwrap_or_default();
        entries
            .iter()
            .map(|entry| {
                let owning_org = entry
                    .org
                    .as_deref()
                    .and_then(|org_id| cloud_orgs.iter().find(|org| org.id == org_id));
                self.render_cloud_machine_block(s, entry, owning_org, active_hosted, index, t, cx)
            })
            .collect()
    }

    /// Dev captures (`cloud-fixture`): five Cloud Machines, the first in
    /// use.
    #[cfg(feature = "dev-capture")]
    pub(in crate::app) fn lab_cloud(&mut self, cx: &mut Context<Self>) {
        let entry = |id: &str, name: &str| CloudEntry {
            id: id.into(),
            name: name.into(),
            org: None,
            updated: None,
            can_rename: false,
            can_delete: false,
        };
        let entries = vec![
            entry("lab-puppy-issues", "puppy-issues"),
            entry("lab-5d5c", "My project 5D5C"),
            entry("lab-68d5", "My project 68D5"),
            entry("lab-44f1", "My project 44F1"),
            entry("lab-to-do", "To-Do-List"),
        ];
        self.lab_cloud = Some((entries, "lab-puppy-issues".into()));
        cx.notify();
    }

    /// The hairline between two computers when either shows its cards;
    /// folded computers stack without one.
    fn rule(t: &Theme) -> Div {
        div()
            .flex_shrink_0()
            .mx(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .my(px(8.))
            .h(px(HAIRLINE))
            .bg(t.border)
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
                // A card that is one terminal closes it; others archive.
                let terminal = (card.sessions.len() == 1 && card.sessions[0].is_terminal())
                    .then(|| card.sessions[0].id.clone());
                let last = match terminal {
                    Some(chat) => MenuItem::new(tr("puppytwo.pane.closeTerminal"))
                        .icon("x")
                        .on_click(act(|s, _, cx, chat| s.close_terminal(chat, cx), chat)),
                    None => {
                        let mut archive = MenuItem::new(tr("puppytwo.sidebar.archive"))
                            .icon("archive")
                            .disabled(running)
                            .on_click(act(|s, _, cx, id| s.archive_card(id, cx), id.clone()));
                        if running {
                            archive = archive.detail(tr("puppytwo.sidebar.stillRunning"));
                        }
                        archive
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
                let mut archive = MenuItem::new(tr("puppytwo.sidebar.archiveSpace"))
                    .icon("archive")
                    .disabled(running)
                    .on_click(act(
                        |s, _, cx, space| s.archive_space(space, cx),
                        space.clone(),
                    ));
                if running {
                    archive = archive.detail(tr("puppytwo.sidebar.stillRunning"));
                }
                menu = menu.separator().item(archive);
            }
            MenuTarget::CloudMachine(project_id) => {
                menu = menu
                    .item(
                        MenuItem::new(tr("cloud.agent.sidebar.newTeamChat"))
                            .icon("plus")
                            .on_click(act(
                                |s, window, cx, id| {
                                    s.open_cloud_project(id.to_owned(), true, window, cx)
                                },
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
                    );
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

impl Render for AgentSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let s = self.sessions.read(cx);
        let t = cx.palette();
        // Cards are numbered in the order they show, for captures and tests.
        let mut index = 0;
        let (local, mut open) = self.render_local_block(s, &mut index, &t, cx);
        let clouds = self.render_cloud_machines(s, &mut index, &t, cx);
        let mut list = v_flex()
            .w_full()
            .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .pt(px(8.))
            .pb(px(12.))
            .child(local);
        if let Some(&(_, first_open)) = clouds.first() {
            if open || first_open {
                list = list.child(Self::rule(&t));
            }
            let mut section = v_flex()
                .id("agent-sidebar-cloud-projects")
                .debug_selector(|| "agent-sidebar-cloud-projects".into())
                .w_full();
            for (at, (block, block_open)) in clouds.into_iter().enumerate() {
                if at > 0 && (open || block_open) {
                    section = section.child(Self::rule(&t));
                }
                section = section.child(block);
                open = block_open;
            }
            list = list.child(section);
        }
        // The space below the cards takes a pane as a card of This Mac's own.
        let pane_place = Place::loose(Machine::Local);
        let rest = div()
            .id("agent-sidebar-rest")
            .flex_1()
            .min_h(px(24.))
            .drag_over::<PaneDrag>({
                let hover = theme::alpha(t.hover, 0.6);
                move |style, _, _, _| style.bg(hover)
            })
            .on_drop(cx.listener(move |s, drag: &PaneDrag, window, cx| {
                s.drop_pane(drag.tab, None, pane_place.clone(), window, cx);
            }));
        let archived = self.render_archived(s, &t, cx);
        let account_footer = self.render_account_footer(&t, cx);
        let menu = self.render_menu(s, cx);
        v_flex()
            .id("agent-sidebar")
            .debug_selector(|| "agent-sidebar".into())
            .relative()
            .size_full()
            .bg(t.sidebar)
            .text_color(t.sidebar_text)
            .child(
                div()
                    .id("agent-sidebar-scroll-frame")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("agent-sidebar-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(list)
                            .child(rest),
                    )
                    .child(crate::ui::scrollbar::vertical(
                        "agent-sidebar-scrollbar",
                        &self.scroll,
                    )),
            )
            .children(archived)
            .children(account_footer)
            .children(menu)
    }
}

fn dot(size: f32, color: Rgba) -> Div {
    div().size(px(size)).rounded_full().bg(color)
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
