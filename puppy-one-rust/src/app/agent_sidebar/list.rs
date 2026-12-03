//! The sidebar's list: each computer is a block — its heading, then its
//! Spaces and loose cards — This Mac first, then the Cloud Machines. A
//! computer or a Space folds to its heading, which then counts its cards and
//! shows the most pressing mark among them. The search above the list keeps
//! only the cards whose name, a session's title or their Space's name holds
//! the words, every block open. The heading of a block scrolled past stays
//! at the top until the block has gone, the next one pushing it out.
use super::*;
use crate::app::command::Escape;
use std::{cell::RefCell, rc::Rc};

/// A block as last painted, in the list's own (unscrolled) coordinates.
pub(super) struct Seen {
    key: String,
    top: Pixels,
    bottom: Pixels,
    open: bool,
}
pub(super) type SeenBlocks = Rc<RefCell<Vec<Seen>>>;

/// What a folded heading sums up: its cards, and the most pressing mark
/// among them.
#[derive(Clone, Copy, Default)]
struct Summary {
    count: usize,
    mark: Option<Mark>,
}

/// One computer's block, and its heading again when it is the one pinned.
struct Block {
    element: AnyElement,
    /// It shows rows under its heading.
    open: bool,
    pinned: Option<AnyElement>,
}

impl AgentSidebar {
    // ------------------------------------------------------------ search

    /// The search field's input, quiet: no frame, the meta size.
    pub(super) fn search_input(window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("puppytwo.sidebar.search"), false, 120, window, cx);
            input.appearance = false;
            input.submit_on_enter = true;
            input.prompt_text = Some((theme::ty().left.meta, theme::ty().left.line_height));
            input.placeholder_color = Some(|t| t.subtle);
            input
        });
        cx.subscribe_in(&input, window, |s, _, event, window, cx| match event {
            InputEvent::Changed => cx.notify(),
            InputEvent::Submit => s.open_first_match(window, cx),
        })
        .detach();
        input
    }

    /// ⌘K: the search takes the keys.
    pub(in crate::app) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let focus = self.search.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        cx.notify();
    }

    /// Escape in the search: the words go and the list is whole again.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.clear(cx));
        window.blur(cx);
        cx.notify();
    }

    /// The words searched for, lower-cased; `None` while the field is empty.
    fn query(&self, cx: &App) -> Option<String> {
        let text = self.search.read(cx).text().trim().to_lowercase();
        (!text.is_empty()).then_some(text)
    }

    fn card_matches(s: &Sessions, card: &Card, query: &str) -> bool {
        let hit = |text: &str| text.to_lowercase().contains(query);
        card.title().is_some_and(hit)
            || card.sessions.iter().any(|session| hit(&session.title))
            || card
                .space
                .as_deref()
                .and_then(|id| s.library().space(id))
                .is_some_and(|space| hit(&space.name))
    }

    /// Enter in the search shows the first card found: This Mac's before
    /// the Cloud Machines', a Space's before the loose ones.
    fn open_first_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.query(cx) else {
            return;
        };
        let s = self.sessions.read(cx);
        let library = s.library();
        let rank = |card: &Card| {
            let space = card
                .space
                .as_deref()
                .and_then(|id| library.spaces.iter().position(|sp| sp.id == id))
                .unwrap_or(usize::MAX);
            (card.machine != Machine::Local, space)
        };
        let first = library
            .cards
            .iter()
            .filter(|c| s.listed(c) && Self::card_matches(s, c, &query))
            .min_by_key(|c| rank(c))
            .map(|c| c.id.clone());
        if let Some(id) = first {
            self.show_card(&id, None, window, cx);
        }
    }

    pub(super) fn render_search(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        let empty = self.search.read(cx).text().is_empty();
        let shortcut = format!(
            "{}K",
            crate::platform::conventions::Conventions::current().primary_modifier_symbol
        );
        h_flex()
            .id("agent-sidebar-search")
            .debug_selector(|| "agent-sidebar-search".into())
            .flex_shrink_0()
            .mx(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .mt(px(2.))
            .mb(px(4.))
            .h(px(HEADING_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + 2.))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(4.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .bg(theme::alpha(t.hover, 0.7))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.subtle)
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|s, _, window, cx| s.focus_search(window, cx)))
            .on_action(cx.listener(|s, _: &Escape, window, cx| s.clear_search(window, cx)))
            .child(
                Icon::new("search")
                    .with_size(px(HEADING_GLYPH - 1.))
                    .stroke(1.8)
                    .color(t.subtle),
            )
            .child(div().flex_1().min_w_0().child(self.search.clone()))
            .when(empty, |d| d.child(div().flex_shrink_0().child(shortcut)))
            .into_any_element()
    }

    // ------------------------------------------------------------ headings

    /// `cards`' count and most pressing mark, of those listed.
    fn summary<'a>(s: &Sessions, cards: impl IntoIterator<Item = &'a Card>) -> Summary {
        cards
            .into_iter()
            .filter(|c| s.listed(c))
            .fold(Summary::default(), |sum, card| Summary {
                count: sum.count + 1,
                mark: sum.mark.max(s.card_mark(card)),
            })
    }

    fn machine_summary(s: &Sessions, machine: &Machine) -> Summary {
        Self::summary(
            s,
            s.library().cards.iter().filter(|c| &c.machine == machine),
        )
    }

    /// A folded heading's trailing count, quiet.
    fn count(count: usize, t: &Theme) -> Option<AnyElement> {
        (count > 0).then(|| {
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::NORMAL)
                .text_color(t.subtle)
                .child(count.to_string())
                .into_any_element()
        })
    }

    /// A computer's heading, the list's outer group. It is set as a
    /// heading, not a row: the meta size, semibold and grey, a mark smaller
    /// than a card's tile, no fill. So the cards under it lead. Folded, it
    /// counts its cards; its count and status give way to its actions on
    /// hover.
    fn machine_heading(
        key: &str,
        mark: AnyElement,
        name: SharedString,
        trailing: Vec<AnyElement>,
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
            .when(!trailing.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap(px(6.))
                        .items_center()
                        .when(has_actions, |d| {
                            d.group_hover(group.clone(), |s| s.invisible())
                        })
                        .children(trailing.into_iter().map(|el| {
                            div()
                                .min_w(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(el)
                        })),
                )
            })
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

    /// A quiet heading inside a computer — a Space's name, or "Chats". A
    /// card dropped on it goes first in its place; a pane dropped on it
    /// becomes a card there. A Space's heading folds it on a click, a
    /// chevron after its name saying so; folded, it counts its cards.
    #[allow(clippy::too_many_arguments)]
    fn render_heading(
        &self,
        key: &str,
        name: SharedString,
        place: Place,
        fold: Option<(bool, Summary)>,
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
        let label: AnyElement = match renaming.clone() {
            Some(input) => div()
                .flex_1()
                .min_w_0()
                .text_size(px(theme::ty().left.content))
                .text_color(t.text)
                .child(input)
                .into_any_element(),
            None => div().min_w_0().truncate().child(name).into_any_element(),
        };
        let folded = fold.is_some_and(|(folded, _)| folded);
        let chevron = fold.filter(|_| renaming.is_none()).map(|_| {
            div()
                .flex_shrink_0()
                .ml(px(3.))
                .when(!folded, |d| {
                    d.invisible().group_hover(group.clone(), |s| s.visible())
                })
                .child(
                    Icon::new(if folded {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    })
                    .with_size(px(11.))
                    .stroke(2.)
                    .color(t.subtle),
                )
        });
        let has_actions = !actions.is_empty();
        let trailing = fold.filter(|(folded, _)| *folded).map(|(_, sum)| {
            h_flex()
                .flex_shrink_0()
                .gap(px(6.))
                .items_center()
                .when(has_actions, |d| {
                    d.group_hover(group.clone(), |s| s.invisible())
                })
                .children(Self::count(sum.count, t))
                .children(
                    sum.mark
                        .map(|mark| Self::status_mark(mark, &format!("space-{key}"), t)),
                )
        });
        let selector = format!("agent-sidebar-heading-{key}");
        let pane_place = place.clone();
        let fold_space = place.space.clone().filter(|_| fold.is_some());
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .relative()
            .mt(px(6.))
            .h(px(26.))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(4.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.subtle)
            .when_some(fold_space.filter(|_| renaming.is_none()), |d, space| {
                d.cursor(theme::clickable_cursor())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.sessions
                            .update(cx, |sessions, cx| sessions.fold_space(&space, !folded, cx));
                    }))
            })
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
            .children(chevron)
            .child(div().flex_1())
            .children(trailing)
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
            .into_any_element()
    }

    // ------------------------------------------------------------ blocks

    /// A Space: its heading, then its cards unless folded (or those found
    /// while searching). `None` when a search finds nothing in it.
    fn render_space(
        &self,
        s: &Sessions,
        space: &Space,
        query: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let place = Place {
            machine: space.machine.clone(),
            space: Some(space.id.clone()),
        };
        let all = s.listed_rows(&place);
        let cards: Vec<&Card> = all
            .iter()
            .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
            .collect();
        if query.is_some() && cards.is_empty() {
            return None;
        }
        let folded = space.folded && query.is_none();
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
                Some((folded, Self::summary(s, &all))),
                actions,
                t,
                cx,
            ));
        let mut block = v_flex().w_full().child(heading);
        if folded {
            return Some(block.into_any_element());
        }
        if all.is_empty() {
            let (drop_place, pane_place) = (place.clone(), place.clone());
            block = block.child(
                div()
                    .id(SharedString::from(format!(
                        "agent-sidebar-space-empty-{}",
                        space.id
                    )))
                    .h(px(28.))
                    .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + CARD_TILE + 9.))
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
        for card in cards {
            block = block.child(self.render_row(s, card, &place, *index, t, cx));
            *index += 1;
        }
        Some(block.into_any_element())
    }

    /// A computer's Spaces, then its loose cards (under "Chats" when it has
    /// Spaces). Returns whether a row shows.
    #[allow(clippy::too_many_arguments)]
    fn render_machine_body(
        &self,
        s: &Sessions,
        machine: &Machine,
        chats_key: &str,
        query: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (Vec<AnyElement>, bool) {
        let first = *index;
        let mut body = Vec::new();
        let spaces: Vec<Space> = s.library().spaces_of(machine).cloned().collect();
        for space in &spaces {
            body.extend(self.render_space(s, space, query, index, t, cx));
        }
        let shown_spaces = !body.is_empty();
        let loose = Place::loose(machine.clone());
        let cards: Vec<Card> = s
            .listed_rows(&loose)
            .into_iter()
            .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
            .collect();
        let chats_heading = match query {
            Some(_) => shown_spaces && !cards.is_empty(),
            None => !spaces.is_empty(),
        };
        if chats_heading {
            body.push(self.render_heading(
                chats_key,
                tr("puppytwo.sidebar.chats").into(),
                loose.clone(),
                None,
                Vec::new(),
                t,
                cx,
            ));
        }
        for card in &cards {
            body.push(self.render_row(s, card, &loose, *index, t, cx));
            *index += 1;
        }
        (body, shown_spaces || *index > first)
    }

    /// This Mac's heading: hovering offers a new Space. While a hosted
    /// Cloud Project is active, clicking it returns to local work;
    /// otherwise it folds the block.
    fn local_heading(
        &self,
        s: &Sessions,
        folded: Option<Summary>,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let hosted = s.hosted_open(cx);
        let key = if pinned { "pinned-local" } else { "local" };
        let trailing: Vec<AnyElement> = folded
            .map(|sum| {
                Self::count(sum.count, t)
                    .into_iter()
                    .chain(
                        sum.mark
                            .map(|mark| Self::status_mark(mark, "machine-local", t)),
                    )
                    .collect()
            })
            .unwrap_or_default();
        let new_space = RowActionButton::new(
            SharedString::from(format!("agent-sidebar-new-space-{key}")),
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
        Self::machine_heading(
            key,
            mark,
            crate::app::agent_bench::this_machine_label().into(),
            trailing,
            vec![new_space],
            t,
        )
        .when(!pinned, |d| {
            d.debug_selector(|| "agent-sidebar-machine".into())
        })
        .cursor(theme::clickable_cursor())
        .on_click(cx.listener(move |s, _, window, cx| {
            if hosted {
                s.return_to_local(window, cx);
            } else {
                s.local_folded = !s.local_folded;
                cx.notify();
            }
        }))
    }

    /// This Mac's block; `None` when a search finds nothing on it.
    fn render_local_block(
        &self,
        s: &Sessions,
        query: Option<&str>,
        pinned: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<Block> {
        const KEY: &str = "local";
        let machine = Machine::Local;
        let expanded = query.is_some() || !self.local_folded;
        let (body, open) = if expanded {
            self.render_machine_body(s, &machine, "chats", query, index, t, cx)
        } else {
            (Vec::new(), false)
        };
        if query.is_some() && !open {
            return None;
        }
        let folded = (!expanded).then(|| Self::machine_summary(s, &machine));
        let element = v_flex()
            .w_full()
            .relative()
            .child(self.recorder(KEY, open))
            .child(self.local_heading(s, folded, false, t, cx))
            .children(body)
            .into_any_element();
        Some(Block {
            element,
            open,
            pinned: (pinned == Some(KEY)).then(|| {
                self.local_heading(s, folded, true, t, cx)
                    .into_any_element()
            }),
        })
    }

    /// A Cloud Machine's heading, wearing its owning Org's livery. Clicking
    /// a folded machine switches to it; clicking the open one folds it.
    #[allow(clippy::too_many_arguments)]
    fn cloud_heading(
        &self,
        s: &Sessions,
        entry: &CloudEntry,
        owning_org: Option<&CloudMachine>,
        is_active: bool,
        folded: Option<Summary>,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let is_live = s.is_cloud_live(&entry.id, cx);
        let is_connecting = !is_live
            && (self.opening_cloud.as_deref() == Some(entry.id.as_str())
                || matches!(
                    s.cloud_state(&entry.id, cx),
                    CloudConnectionState::Connecting { .. }
                ));
        let key = if pinned {
            format!("pinned-{}", entry.id)
        } else {
            entry.id.clone()
        };
        let mut trailing: Vec<AnyElement> = folded
            .and_then(|sum| Self::count(sum.count, t))
            .into_iter()
            .collect();
        if is_connecting {
            trailing.push(
                Spinner::new(
                    SharedString::from(format!("agent-sidebar-cloud-opening-{key}")),
                    theme::alpha(t.muted, 0.35),
                    t.text,
                )
                .into_any_element(),
            );
        } else if let Some(mark) = folded.and_then(|sum| sum.mark) {
            trailing.push(Self::status_mark(mark, &format!("machine-{key}"), t));
        } else if is_live {
            trailing.push(dot(6., t.success).into_any_element());
        }
        let new_chat_id = entry.id.clone();
        let new_chat = RowActionButton::new(
            SharedString::from(format!("agent-sidebar-cloud-new-{key}")),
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
        Self::machine_heading(
            &key,
            mark,
            entry.name.clone().into(),
            trailing,
            vec![new_chat],
            t,
        )
        .when(!pinned, |d| d.debug_selector(move || selector.clone()))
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
        }))
    }

    /// One Cloud Machine (`CloudEntry`), a peer of This Mac: its heading,
    /// then its Spaces and loose cards. The machine in use (or holding the
    /// card shown) opens; the others fold to their heading. `None` when a
    /// search finds nothing on it.
    #[allow(clippy::too_many_arguments)]
    fn render_cloud_machine_block(
        &self,
        s: &Sessions,
        entry: &CloudEntry,
        owning_org: Option<&CloudMachine>,
        active_hosted: Option<&str>,
        query: Option<&str>,
        pinned: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<Block> {
        let is_active = active_hosted == Some(entry.id.as_str());
        let machine_id = Machine::Cloud(entry.id.clone());
        let holds_shown = s
            .shown()
            .and_then(|id| s.library().card(id))
            .is_some_and(|card| card.machine == machine_id);
        let expanded = query.is_some()
            || ((is_active || holds_shown) && !self.collapsed_cloud.contains(&entry.id));
        let chats_key = format!("cloud-chats-{}", entry.id);
        let (body, open) = if expanded {
            self.render_machine_body(s, &machine_id, &chats_key, query, index, t, cx)
        } else {
            (Vec::new(), false)
        };
        if query.is_some() && !open {
            return None;
        }
        let folded = (!expanded).then(|| Self::machine_summary(s, &machine_id));
        let heading = |pinned: bool| {
            self.cloud_heading(s, entry, owning_org, is_active, folded, pinned, t, cx)
        };
        let element = v_flex()
            .w_full()
            .relative()
            .child(self.recorder(&entry.id, open))
            .child(heading(false))
            .children(body)
            .into_any_element();
        Some(Block {
            element,
            open,
            pinned: (pinned == Some(entry.id.as_str())).then(|| heading(true).into_any_element()),
        })
    }

    /// Every Cloud Machine's block, or one heading saying the list is
    /// loading or failed. Personal/Team Org is ownership and livery, never a
    /// tier of its own.
    fn render_cloud_machines(
        &self,
        s: &Sessions,
        query: Option<&str>,
        pinned: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<Block> {
        #[cfg(feature = "dev-capture")]
        if let Some((entries, active)) = &self.lab_cloud {
            return self.cloud_blocks(s, entries, Some(active), query, pinned, index, t, cx);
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
        if entries.is_empty() {
            if query.is_some() {
                return Vec::new();
            }
            let cloud_mark = || {
                Icon::product(ProductIcon::Cloud)
                    .with_size(px(HEADING_GLYPH))
                    .stroke(1.8)
                    .color(t.muted)
                    .into_any_element()
            };
            let heading = match &catalog.state {
                CatalogState::Loading => Self::machine_heading(
                    "cloud-loading",
                    cloud_mark(),
                    tr("cloud.home.loading").into(),
                    vec![
                        Spinner::new(
                            "agent-sidebar-cloud-loading-spinner",
                            theme::alpha(t.muted, 0.35),
                            t.muted,
                        )
                        .into_any_element(),
                    ],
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
                    Vec::new(),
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
            return vec![Block {
                element: heading.into_any_element(),
                open: false,
                pinned: None,
            }];
        }
        self.cloud_blocks(
            s,
            &entries,
            active_hosted.as_deref(),
            query,
            pinned,
            index,
            t,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn cloud_blocks(
        &self,
        s: &Sessions,
        entries: &[CloudEntry],
        active_hosted: Option<&str>,
        query: Option<&str>,
        pinned: Option<&str>,
        index: &mut usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<Block> {
        let cloud_orgs: Vec<CloudMachine> = crate::features::cloud::global_machines_read(cx)
            .map(|m| m.machines().to_vec())
            .unwrap_or_default();
        entries
            .iter()
            .filter_map(|entry| {
                let owning_org = entry
                    .org
                    .as_deref()
                    .and_then(|org_id| cloud_orgs.iter().find(|org| org.id == org_id));
                self.render_cloud_machine_block(
                    s,
                    entry,
                    owning_org,
                    active_hosted,
                    query,
                    pinned,
                    index,
                    t,
                    cx,
                )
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

    /// Dev captures (`sidebar-search:<words>`): the search holds `words`.
    #[cfg(feature = "dev-capture")]
    pub(in crate::app) fn lab_search(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
        self.search
            .update(cx, |input, cx| input.set_text(words, cx));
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

    // ------------------------------------------------------------ pinning

    /// Notes where block `key` was painted, unscrolled, for pinning.
    fn recorder(&self, key: &str, open: bool) -> impl IntoElement {
        let (seen, scroll, key) = (self.seen.clone(), self.scroll.clone(), key.to_owned());
        canvas(
            move |bounds, _, _| {
                let offset = scroll.offset().y;
                seen.borrow_mut().push(Seen {
                    key,
                    top: bounds.top() - offset,
                    bottom: bounds.bottom() - offset,
                    open,
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The open block whose heading has scrolled past the top while its
    /// rows still show, and how far the next block has pushed its pinned
    /// heading up (zero or less).
    fn pinned(&self) -> Option<(String, Pixels)> {
        let top = self.scroll.bounds().top() - self.scroll.offset().y;
        let seen = self.seen.borrow();
        seen.iter()
            .find(|b| b.open && b.top < top - px(1.) && b.bottom > top)
            .map(|b| {
                let room = b.bottom - top - px(HEADING_HEIGHT);
                (b.key.clone(), if room < px(0.) { room } else { px(0.) })
            })
    }

    /// The list (every computer's block, hairlines between open ones) and
    /// the heading pinned over its top, if any.
    pub(super) fn render_list(
        &self,
        s: &Sessions,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let query = self.query(cx);
        let query = query.as_deref();
        let pinned = self.pinned();
        let pinned_key = pinned.as_ref().map(|(key, _)| key.as_str());
        // Cards are numbered in the order they show, for captures and tests.
        let mut index = 0;
        let local = self.render_local_block(s, query, pinned_key, &mut index, t, cx);
        let clouds = self.render_cloud_machines(s, query, pinned_key, &mut index, t, cx);
        // Painted first: the blocks noted last frame give way to this one's.
        let seen = self.seen.clone();
        let restart = canvas(move |_, _, _| seen.borrow_mut().clear(), |_, _, _, _| {})
            .w_full()
            .h(px(0.));
        let mut list = v_flex()
            .w_full()
            .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .pt(px(8.))
            .pb(px(12.))
            .child(restart);
        let mut heading = None;
        let mut prev_open = None;
        if let Some(block) = local {
            prev_open = Some(block.open);
            heading = heading.or(block.pinned);
            list = list.child(block.element);
        }
        if !clouds.is_empty() {
            let mut section = v_flex()
                .id("agent-sidebar-cloud-projects")
                .debug_selector(|| "agent-sidebar-cloud-projects".into())
                .w_full();
            let mut first = true;
            for block in clouds {
                if prev_open.is_some_and(|open| open || block.open) {
                    let rule = Self::rule(t);
                    if first {
                        list = list.child(rule);
                    } else {
                        section = section.child(rule);
                    }
                }
                first = false;
                prev_open = Some(block.open);
                heading = heading.or(block.pinned);
                section = section.child(block.element);
            }
            list = list.child(section);
        }
        if query.is_some() && index == 0 {
            list = list.child(
                div()
                    .id("agent-sidebar-no-matches")
                    .debug_selector(|| "agent-sidebar-no-matches".into())
                    .h(px(HEADING_HEIGHT))
                    .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + 2.))
                    .flex()
                    .items_center()
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.subtle)
                    .child(tr("puppytwo.sidebar.noMatches")),
            );
        }
        let pinned = pinned.zip(heading).map(|((_, push), heading)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(HEADING_HEIGHT))
                .overflow_hidden()
                .child(
                    div()
                        .id("agent-sidebar-pinned")
                        .debug_selector(|| "agent-sidebar-pinned".into())
                        .absolute()
                        .top(push)
                        .left_0()
                        .right_0()
                        .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
                        .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                        .bg(t.sidebar)
                        .occlude()
                        .child(heading),
                )
                .into_any_element()
        });
        (list.into_any_element(), pinned)
    }
}
