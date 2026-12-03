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

mod list;

/// What Puppy Two's Agent sidebar asks of the window shell.
pub(in crate::app) enum AgentSidebarEvent {
    /// Opens a hosted Cloud Project from the sidebar (optionally starting a
    /// fresh hosted Team Channel once inside).
    OpenCloudProject { project_id: String, new_chat: bool },
    /// Speculatively warms a folded Cloud Machine in the background when the
    /// user expands its sidebar group, without changing the active context.
    PrewarmCloudMachine(String),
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
    /// The search over the list (⌘K).
    search: Entity<TextInput>,
    /// Where each computer's block was last painted, for pinning headings.
    seen: list::SeenBlocks,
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
            search: Self::search_input(window, cx),
            seen: Default::default(),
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

    fn prewarm_if_cold(&self, project_id: &str, cx: &mut Context<Self>) {
        if !self.sessions.read(cx).is_cloud_live(project_id, cx)
            && matches!(
                self.sessions.read(cx).cloud_state(project_id, cx),
                CloudConnectionState::Cold
            )
        {
            cx.emit(AgentSidebarEvent::PrewarmCloudMachine(
                project_id.to_owned(),
            ));
        }
    }

    fn toggle_cloud_project_collapsed(&mut self, project_id: String, cx: &mut Context<Self>) {
        if self.collapsed_cloud.remove(&project_id) {
            self.prewarm_if_cold(&project_id, cx);
        } else {
            self.collapsed_cloud.insert(project_id);
        }
        cx.notify();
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
        let (list, pinned) = self.render_list(s, &t, cx);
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
            .child(self.render_search(&t, cx))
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
                            // A scroll moves the pinned heading: draw again.
                            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                            .child(list)
                            .child(rest),
                    )
                    .children(pinned)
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
