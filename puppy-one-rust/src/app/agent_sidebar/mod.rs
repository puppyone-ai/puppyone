//! Puppy Two's left sidebar, laid out like a terminal's session list: the
//! machine (This Mac) heads its Spaces — groups the user makes, names and
//! fills — and its loose cards. A card is a workspace: clicked, it shows its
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
/// The mark's size on a row's tile.
const TILE_GLYPH: f32 = 14.;
/// How far each tile behind a card's top one peeks out above it, and how
/// much narrower it is on each side.
const STACK_STEP: f32 = 3.;
const STACK_INSET: f32 = 2.;

/// What a card's or a Space's menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum MenuTarget {
    Card(String),
    Space(String),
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
    /// Whether the shared bottom Account popover menu is open.
    account_menu_open: bool,
    menu: Option<SidebarMenu>,
    renaming: Option<(Naming, Entity<TextInput>)>,
    archived_open: bool,
    scroll: ScrollHandle,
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
            account_menu_open: false,
            menu: None,
            renaming: None,
            archived_open: false,
            scroll: ScrollHandle::new(),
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
        self.sessions
            .update(cx, |s, cx| s.new_session(space, window, cx));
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
        let mark = Self::row_mark(front.and_then(|c| s.icon_key(c, cx)).as_deref(), t);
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
                .w(px(metric::SIDEBAR_ICON_SLOT - 2. * STACK_INSET * depth))
                .bg(theme::alpha(t.text, 0.22 - 0.08 * depth))
        });
        div()
            .relative()
            .size(px(metric::SIDEBAR_ICON_SLOT))
            .flex_shrink_0()
            .children(peeking)
            .child(mark.absolute().top_0().left_0())
            .into_any_element()
    }

    /// The tile under a row's mark: the sidebar's own ground, a hairline
    /// edge.
    fn tile(t: &Theme) -> Div {
        div()
            .size(px(metric::SIDEBAR_ICON_SLOT))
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
        let shown = !s.hosted_open(cx) && s.shown() == Some(id.as_str());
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
            .leading(Self::card_mark(s, card, t, cx))
            .when(draft, |r| r.text_color(t.subtle))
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
        let shown = self.sessions.read(cx).shown().map(str::to_owned);
        match shown {
            Some(id) => self.show_card(&id, None, window, cx),
            None => self.new_session(None, window, cx),
        }
    }

    /// The machine's head: its mark and name; hovering offers a new Space.
    /// While a hosted Cloud Project is active, clicking This Mac returns to
    /// local work.
    fn render_machine(&self, s: &Sessions, t: &Theme, cx: &Context<Self>) -> AnyElement {
        let hosted = s.hosted_open(cx);
        let hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.6)
        } else {
            t.hover
        };
        h_flex()
            .id("agent-sidebar-machine")
            .debug_selector(|| "agent-sidebar-machine".into())
            .group("agent-sidebar-machine")
            .h(px(theme::control()))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(2.))
            .gap(px(8.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.content))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.sidebar_text)
            .when(hosted, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|s, _, window, cx| s.return_to_local(window, cx)))
            })
            .child(
                div()
                    .size(px(metric::SIDEBAR_ICON_SLOT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::product(ProductIcon::Local)
                            .with_size(px(16.))
                            .stroke(1.7)
                            .color(t.muted),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(super::agent_bench::this_machine_label()),
            )
            .child(
                div()
                    .invisible()
                    .group_hover("agent-sidebar-machine", |s| s.visible())
                    .child(
                        RowActionButton::new(
                            "agent-sidebar-new-space",
                            Icon::new("plus").small().stroke(1.8),
                        )
                        .label(tr("puppytwo.sidebar.newSpace"))
                        .on_click(cx.listener(|s, _, window, cx| {
                            cx.stop_propagation();
                            s.new_space(Machine::Local, None, window, cx);
                        })),
                    ),
            )
            .into_any_element()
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
            .mt(px(10.))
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

    fn open_hosted_channel(
        &mut self,
        session: crate::workspace::cloud::agent::Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.sessions
            .update(cx, |s, cx| s.open_hosted_channel(session, window, cx));
    }

    fn new_hosted_team_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.sessions
            .update(cx, |s, cx| s.new_hosted_team_chat(window, cx));
    }

    fn open_cloud_project(
        &mut self,
        project_id: String,
        new_chat: bool,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.account_menu_open = false;
        self.collapsed_cloud.remove(&project_id);
        cx.emit(AgentSidebarEvent::OpenCloudProject {
            project_id,
            new_chat,
        });
        cx.notify();
    }

    fn toggle_cloud_project_collapsed(&mut self, project_id: String, cx: &mut Context<Self>) {
        if !self.collapsed_cloud.remove(&project_id) {
            self.collapsed_cloud.insert(project_id);
        }
        cx.notify();
    }

    /// Cloud Projects from the shared `CloudCatalog`, rendered as peer computer
    /// heads alongside `This Mac`. Clicking an inactive Cloud Project enters
    /// its hosted workspace (Agent + right ContextDrawer); the active Cloud
    /// Project expands its hosted Team Channels and private threads directly
    /// beneath its header.
    /// Renders one hosted Cloud Project row and (when expanded) its live Team
    /// Channels / private chats under its owning Cloud Machine.
    #[allow(clippy::too_many_arguments)]
    fn render_cloud_project_row(
        &self,
        entry: &CloudEntry,
        project_idx: usize,
        active_hosted: Option<&str>,
        channels: &[crate::workspace::cloud::agent::Session],
        under_machine: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let is_active = active_hosted == Some(entry.id.as_str());
        let is_opening = self.opening_cloud.as_deref() == Some(entry.id.as_str());
        let expanded = is_active && !self.collapsed_cloud.contains(&entry.id);
        let group = SharedString::from(format!("agent-sidebar-cloud-project-{project_idx}"));
        let selector = format!("agent-sidebar-cloud-project-{}", entry.id);
        let click_id = entry.id.clone();
        let new_chat_id = entry.id.clone();
        let trailing: AnyElement = if is_opening {
            div()
                .pr(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new(
                    SharedString::from(format!("agent-sidebar-cloud-opening-{}", entry.id)),
                    theme::alpha(t.muted, 0.35),
                    t.text,
                ))
                .into_any_element()
        } else {
            div()
                .when(!is_active, |d| {
                    d.invisible()
                        .group_hover(group.clone(), |s| s.visible())
                })
                .child(
                    RowActionButton::new(
                        SharedString::from(format!("agent-sidebar-cloud-new-{}", entry.id)),
                        Icon::new("plus").small().stroke(1.8),
                    )
                    .label(tr("cloud.agent.sidebar.newTeamChat"))
                    .on_click(cx.listener(move |s, _, window, cx| {
                        cx.stop_propagation();
                        if is_active {
                            s.new_hosted_team_chat(window, cx);
                        } else {
                            s.open_cloud_project(new_chat_id.clone(), true, cx);
                        }
                    })),
                )
                .into_any_element()
        };
        let selected_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.86)
        } else {
            t.selected
        };
        let selected_hover = if t.agent_stage { t.hover } else { t.selected };
        let idle_hover = if t.agent_stage {
            theme::alpha(t.hover, 0.6)
        } else {
            t.hover
        };
        let icon = if under_machine {
            ProductIcon::Folder
        } else {
            ProductIcon::Cloud
        };
        let mut block = v_flex().w_full().child(
            h_flex()
                .id(SharedString::from(format!(
                    "agent-sidebar-cloud-{}",
                    entry.id
                )))
                .debug_selector(move || selector.clone())
                .group(group)
                .h(px(theme::control()))
                .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                .pr(px(2.))
                .gap(px(8.))
                .items_center()
                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                .cursor(theme::clickable_cursor())
                .text_size(px(theme::ty().left.content))
                .font_weight(if under_machine {
                    FontWeight::NORMAL
                } else {
                    FontWeight::MEDIUM
                })
                .when(is_active, |d| {
                    d.bg(selected_bg)
                        .text_color(t.text)
                        .hover(move |s| s.bg(selected_hover))
                })
                .when(!is_active, |d| {
                    d.text_color(t.sidebar_text)
                        .hover(move |s| s.bg(idle_hover))
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    if is_active {
                        s.toggle_cloud_project_collapsed(click_id.clone(), cx);
                    } else {
                        s.open_cloud_project(click_id.clone(), false, cx);
                    }
                }))
                .child(
                    div()
                        .size(px(metric::SIDEBAR_ICON_SLOT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::product(icon)
                                .with_size(px(15.))
                                .stroke(1.7)
                                .color(if is_active { t.brand_blue } else { t.muted }),
                        ),
                )
                .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()))
                .child(trailing),
        );
        if expanded {
            for (idx, session) in channels.iter().enumerate() {
                let shared = session.is_shared();
                let title = session
                    .title
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| {
                        tr(if shared {
                            "cloud.agent.channel.team"
                        } else {
                            "agent.header.newChat"
                        })
                        .to_string()
                    });
                let icon_name = if shared { "users" } else { "message-square" };
                let mark = Self::tile(t)
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(icon_name)
                            .with_size(px(12.))
                            .stroke(1.8)
                            .color(t.muted),
                    )
                    .into_any_element();
                let click_session = session.clone();
                block = block.child(
                    SidebarRow::new(SharedString::from(format!(
                        "agent-sidebar-cloud-ch-{project_idx}-{idx}"
                    )))
                    .debug_selector(move || format!("agent-sidebar-cloud-channel-{idx}"))
                    .variant(RowVariant::Nav)
                    .leading(mark)
                    .label(title)
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.open_hosted_channel(click_session.clone(), window, cx);
                    })),
                );
            }
        }
        block.into_any_element()
    }

    /// Renders each Cloud Machine (`Personal Machine`, `<Team> Machine`) under
    /// the same 4-level `Machine → Space → Card → Session` hierarchy as
    /// `This Mac`, hosting its user Spaces, Cards, and Cloud Projects.
    fn render_cloud_machines(
        &self,
        s: &Sessions,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let cloud_on = crate::features::flags::cloud_enabled(&self.preferences, cx);
        let signed_in = matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
        let active_hosted = s.hosted_project(cx);
        if !(cloud_on && signed_in) && active_hosted.is_none() {
            return None;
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
        let cloud_machines: Vec<CloudMachine> = crate::features::cloud::global_machines_read(cx)
            .map(|m| m.machines().to_vec())
            .unwrap_or_default();
        let mut section = v_flex()
            .id("agent-sidebar-cloud-projects")
            .debug_selector(|| "agent-sidebar-cloud-projects".into())
            .w_full()
            .mb(px(8.));
        if entries.is_empty() && cloud_machines.is_empty() {
            match &catalog.state {
                CatalogState::Loading => {
                    section = section.child(
                        h_flex()
                            .id("agent-sidebar-cloud-loading")
                            .debug_selector(|| "agent-sidebar-cloud-loading".into())
                            .h(px(theme::control()))
                            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                            .pr(px(6.))
                            .gap(px(8.))
                            .items_center()
                            .text_size(px(theme::ty().left.meta))
                            .text_color(t.subtle)
                            .child(
                                div()
                                    .size(px(metric::SIDEBAR_ICON_SLOT))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::product(ProductIcon::Cloud)
                                            .with_size(px(16.))
                                            .stroke(1.7)
                                            .color(t.muted),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(tr("cloud.home.loading")),
                            )
                            .child(Spinner::new(
                                "agent-sidebar-cloud-loading-spinner",
                                theme::alpha(t.muted, 0.35),
                                t.muted,
                            )),
                    );
                    return Some(section.into_any_element());
                }
                CatalogState::Failed => {
                    section = section.child(
                        SidebarRow::new("agent-sidebar-cloud-retry")
                            .debug_selector(|| "agent-sidebar-cloud-retry".into())
                            .variant(RowVariant::Launcher)
                            .leading(
                                div()
                                    .size(px(metric::SIDEBAR_ICON_SLOT))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::product(ProductIcon::Cloud)
                                            .with_size(px(16.))
                                            .stroke(1.7)
                                            .color(t.muted),
                                    ),
                            )
                            .label(format!(
                                "{} · {}",
                                tr("cloud.home.location.cloud"),
                                tr("common.action.retry")
                            ))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.menu = None;
                                cx.emit(AgentSidebarEvent::RefreshCloudCatalog);
                            })),
                    );
                    return Some(section.into_any_element());
                }
                CatalogState::Idle | CatalogState::Ready(_) => return None,
            }
        }

        let channels = s.hosted_sessions(cx);
        let mut project_idx = 0usize;
        let mut placed_entry_ids: HashSet<String> = HashSet::new();

        for (m_idx, machine) in cloud_machines.iter().enumerate() {
            let machine_id = machine.machine_id();
            let owned_entries: Vec<&CloudEntry> = entries
                .iter()
                .filter(|e| e.org.as_deref() == Some(machine.id.as_str()))
                .collect();
            let spaces: Vec<Space> = s.library().spaces_of(&machine_id).cloned().collect();
            let loose = Place::loose(machine_id.clone());
            let loose_cards = s.listed_rows(&loose);
            if !(cloud_on && signed_in)
                && owned_entries.is_empty()
                && spaces.is_empty()
                && loose_cards.is_empty()
            {
                continue;
            }
            for e in &owned_entries {
                placed_entry_ids.insert(e.id.clone());
            }
            let group_id = SharedString::from(format!("agent-sidebar-cloud-machine-{m_idx}"));
            let new_space_machine = machine_id.clone();
            let selector = format!("agent-sidebar-machine-cloud-{}", machine.id);
            let machine_head = h_flex()
                .id(SharedString::from(format!(
                    "agent-sidebar-machine-cloud-{}",
                    machine.id
                )))
                .debug_selector(move || selector.clone())
                .group(group_id.clone())
                .h(px(theme::control()))
                .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                .pr(px(2.))
                .gap(px(8.))
                .items_center()
                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                .text_size(px(theme::ty().left.content))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.sidebar_text)
                .when(m_idx > 0, |d| d.mt(px(4.)))
                .child(
                    div()
                        .size(px(metric::SIDEBAR_ICON_SLOT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            crate::features::cloud::machine_mark(machine)
                                .size(MachineMarkSize::Medium),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(crate::features::cloud::machine_name(machine)),
                )
                .child(
                    div()
                        .invisible()
                        .group_hover(group_id, |s| s.visible())
                        .child(
                            RowActionButton::new(
                                SharedString::from(format!(
                                    "agent-sidebar-new-space-cloud-{}",
                                    machine.id
                                )),
                                Icon::new("plus").small().stroke(1.8),
                            )
                            .label(tr("puppytwo.sidebar.newSpace"))
                            .on_click(cx.listener(move |s, _, window, cx| {
                                cx.stop_propagation();
                                s.new_space(new_space_machine.clone(), None, window, cx);
                            })),
                        ),
                );
            section = section.child(machine_head);
            for space in &spaces {
                section = section.child(self.render_space(s, space, index, t, cx));
            }
            for card in &loose_cards {
                section = section.child(self.render_row(s, card, &loose, *index, t, cx));
                *index += 1;
            }
            for entry in owned_entries {
                section = section.child(self.render_cloud_project_row(
                    entry,
                    project_idx,
                    active_hosted.as_deref(),
                    &channels,
                    true,
                    t,
                    cx,
                ));
                project_idx += 1;
            }
        }

        // Fallback for cloud entries whose owning Cloud Machine is not loaded yet.
        for entry in &entries {
            if placed_entry_ids.contains(&entry.id) {
                continue;
            }
            section = section.child(self.render_cloud_project_row(
                entry,
                project_idx,
                active_hosted.as_deref(),
                &channels,
                false,
                t,
                cx,
            ));
            project_idx += 1;
        }

        Some(section.into_any_element())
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
        let machine = Machine::Local;
        // Cards are numbered in the order they show, for captures and tests.
        let mut index = 0;
        let cloud_section = self.render_cloud_machines(s, &mut index, &t, cx);
        let mut list = v_flex()
            .w_full()
            .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .pt(px(8.))
            .pb(px(12.))
            .children(cloud_section)
            .child(self.render_machine(s, &t, cx));
        let spaces: Vec<Space> = s.library().spaces_of(&machine).cloned().collect();
        for space in &spaces {
            list = list.child(self.render_space(s, space, &mut index, &t, cx));
        }
        let loose = Place::loose(machine);
        let cards = s.listed_rows(&loose);
        if !spaces.is_empty() {
            list = list.child(self.render_heading(
                "chats",
                tr("puppytwo.sidebar.chats").into(),
                loose.clone(),
                Vec::new(),
                &t,
                cx,
            ));
        }
        for card in &cards {
            list = list.child(self.render_row(s, card, &loose, index, &t, cx));
            index += 1;
        }
        // The space below the cards takes a pane as a card of its own.
        let pane_place = loose.clone();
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
