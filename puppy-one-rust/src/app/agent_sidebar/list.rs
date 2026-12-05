//! The sidebar's virtualized list: builds the flat [`SidebarLayout`] only when
//! sidebar state changes, renders only the visible rows requested by
//! `gpui::list`, and paints the sticky computer heading directly from
//! `ListState::logical_scroll_top()` in the exact same frame (zero `canvas`
//! probes, zero 1-frame lag, zero top flicker).
use super::layout::{
    BOTTOM_PAD, GuideCap, GuideLine, LayoutBuilder, MACHINE_GAP, MachineBlockSpan, MachineMeta,
    SidebarLayout, SidebarRow, SidebarRowKind, Summary, TOP_PAD,
};
use super::*;
use crate::app::command::Escape;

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
            InputEvent::Changed => s.mark_dirty(cx),
            InputEvent::Submit => s.open_first_match(window, cx),
        })
        .detach();
        input
    }

    /// ⌘K: reveal the search and give it keyboard focus.
    pub(in crate::app) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.customizing = None;
        self.search_open = true;
        let focus = self.search.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        self.mark_dirty(cx);
    }

    /// Escape in the search: clear, hide the field, and restore the full list.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.clear(cx));
        self.search_open = false;
        window.blur(cx);
        self.mark_dirty(cx);
    }

    /// The words searched for, lower-cased; `None` while the field is closed or empty.
    fn query(&self, cx: &App) -> Option<String> {
        if !self.search_open {
            return None;
        }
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

    /// First-row `New chat` action (`ade-sidebar-new/v1.html`, Scheme A):
    /// aligned to the computer/card column, same height as a card row, with the
    /// `⌘T` shortcut revealed on hover only.
    pub(super) fn render_new_chat_row(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        let group: SharedString = "agent-sidebar-new-thread-row".into();
        let shortcut = format!(
            "{}T",
            crate::platform::conventions::Conventions::current().primary_modifier_symbol
        );
        div()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .pt(px(2.))
            .pb(px(4.))
            .child(
                h_flex()
                    .id("agent-sidebar-new-thread")
                    .debug_selector(|| "agent-sidebar-new-thread".into())
                    .group(group.clone())
                    .w_full()
                    .min_w_0()
                    .h(px(theme::control()))
                    .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET))
                    .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
                    .gap(px(AVATAR_GAP))
                    .items_center()
                    .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                    .text_size(px(theme::ty().left.content))
                    .line_height(px(theme::ty().left.line_height))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.sidebar_text)
                    .cursor(theme::clickable_cursor())
                    .hover({
                        let bg = t.hover;
                        let fg = t.text;
                        move |s| s.bg(bg).text_color(fg)
                    })
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentSidebarEvent::NewThread);
                    }))
                    .child(
                        div()
                            .size(px(AVATAR))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new("square-pen")
                                    .with_size(px(ROW_MARK))
                                    .stroke(1.8)
                                    .color(t.muted)
                                    .group_hover_color(group.clone(), t.text),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(tr("puppytwo.sidebar.newChat")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(theme::ty().left.meta))
                            .text_color(t.subtle)
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(shortcut),
                    ),
            )
            .into_any_element()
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
            .h(px(SEARCH_HEIGHT))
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

    /// `cards`' total count, most pressing mark, and per-status counts of those listed.
    fn summary<'a>(s: &Sessions, cards: impl IntoIterator<Item = &'a Card>) -> Summary {
        cards
            .into_iter()
            .filter(|c| s.listed(c))
            .fold(Summary::default(), |mut sum, card| {
                sum.count += 1;
                let mark = s.card_mark(card);
                sum.mark = sum.mark.max(mark);
                match mark {
                    Some(Mark::Running) => sum.running += 1,
                    Some(Mark::Waiting) => sum.waiting += 1,
                    Some(Mark::Failed) => sum.failed += 1,
                    Some(Mark::Unread) => sum.unread += 1,
                    None => {}
                }
                sum
            })
    }

    /// Compact right-side `[icon] count` chips shown on a folded machine or Space
    /// heading for every active status inside it (`ade-sidebar-status/v1.1.html`).
    fn folded_status_marks(sum: Summary, key: &str, t: &Theme) -> Vec<AnyElement> {
        let entries = [
            (Mark::Running, "running", sum.running, t.subtle),
            (Mark::Waiting, "waiting", sum.waiting, t.accent),
            (Mark::Failed, "failed", sum.failed, t.danger),
            (Mark::Unread, "unread", sum.unread, t.subtle),
        ];
        entries
            .into_iter()
            .filter(|(_, _, count, _)| *count > 0)
            .map(|(mark, slug, count, color)| {
                let chip_selector = format!("agent-sidebar-folded-{slug}-{key}");
                h_flex()
                    .debug_selector(move || chip_selector.clone())
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(3.))
                    .text_size(px(theme::ty().left.meta))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(color)
                    .child(Self::status_mark(mark, &format!("{key}-{slug}"), 15.))
                    .child(count.to_string())
                    .into_any_element()
            })
            .collect()
    }

    fn machine_summary(s: &Sessions, machine: &Machine) -> Summary {
        Self::summary(
            s,
            s.library().cards.iter().filter(|c| &c.machine == machine),
        )
    }

    /// A folded heading's inline count, quiet and tucked right beside its title.
    fn count(count: usize, selector: Option<String>, t: &Theme) -> Option<AnyElement> {
        (count > 0).then(|| {
            div()
                .when_some(selector, |d, sel| d.debug_selector(move || sel.clone()))
                .flex_shrink_0()
                .text_size(px(theme::ty().left.meta))
                .font_weight(FontWeight::NORMAL)
                .text_color(t.subtle)
                .child(count.to_string())
                .into_any_element()
        })
    }

    /// A computer's heading, the list's outer group, set as an avatar heads
    /// a run of messages.
    #[allow(clippy::too_many_arguments)]
    fn machine_heading(
        key: &str,
        mark: AnyElement,
        name: SharedString,
        ink: Rgba,
        count: Option<AnyElement>,
        disclosure: Option<(bool, motion::DisclosureFrame)>,
        on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        trailing: Vec<AnyElement>,
        actions: Vec<AnyElement>,
        t: &Theme,
    ) -> Stateful<Div> {
        let group = SharedString::from(format!("agent-sidebar-machine-{key}"));
        let has_actions = !actions.is_empty();
        let chevron = disclosure.map(|(is_folded, frame)| {
            let selector = format!("agent-sidebar-machine-chevron-{key}");
            let chevron_hover = t.selected;
            div()
                .id(SharedString::from(format!(
                    "agent-sidebar-machine-chevron-btn-{key}"
                )))
                .debug_selector(move || selector.clone())
                .flex_shrink_0()
                .size(px(20.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .when(!is_folded && !frame.animating, |d| {
                    d.opacity(0.45)
                        .group_hover(group.clone(), |s| s.opacity(1.0))
                })
                .hover(move |s| s.bg(chevron_hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_toggle(event, window, cx);
                })
                .child(
                    Icon::new("chevron-right")
                        .rotate(frame.openness * std::f32::consts::FRAC_PI_2)
                        .with_size(px(11.))
                        .stroke(2.)
                        .color(t.subtle)
                        .group_hover_color(group.clone(), t.muted),
                )
        });
        let row_hover = t.hover;
        h_flex()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .h(px(theme::control()))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(AVATAR_GAP))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .hover(move |s| s.bg(row_hover))
            .text_size(px(theme::ty().left.content))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .child(
                div()
                    .size(px(AVATAR))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.))
                    .when(has_actions && trailing.is_empty(), |d| {
                        d.group_hover(group.clone(), |s| {
                            s.pr(px(metric::TREE_ROW_ACTION_SIZE))
                        })
                    })
                    .child(div().min_w_0().truncate().child(name))
                    .children(count)
                    .children(chevron),
            )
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

    /// IDE View-style 1px vertical indent guide inside a container (used during
    /// the 220ms animated disclosure clip).
    fn guide_line(x: f32, t: &Theme, selector: Option<String>) -> Div {
        div()
            .when_some(selector, |d, sel| d.debug_selector(move || sel.clone()))
            .absolute()
            .left(px(x))
            .top(px(2.))
            .bottom(px(4.))
            .w(px(1.))
            .bg(t.guide)
    }

    /// Per-row 1px vertical indent guide segment for virtualized flat rows so
    /// adjacent rows form one continuous line without a wrapper container.
    fn guide_segment(x: f32, guide: &GuideLine, t: &Theme) -> Div {
        let base = div()
            .when_some(guide.selector.clone(), |d, sel| {
                d.debug_selector(move || sel.clone())
            })
            .absolute()
            .left(px(x))
            .w(px(1.))
            .bg(t.guide);
        match guide.cap {
            GuideCap::Middle => base.top_0().bottom_0(),
            GuideCap::First => base.top(px(2.)).bottom_0(),
            GuideCap::Last => base.top_0().bottom(px(4.)),
            GuideCap::Only => base.top(px(2.)).bottom(px(4.)),
        }
    }

    fn machine_body(key: &str, body: Vec<AnyElement>, ghost: bool, t: &Theme) -> Div {
        let has_body = !body.is_empty();
        let selector = (!ghost).then(|| format!("agent-sidebar-guide-{key}"));
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .pl(px(BODY_INSET))
            .when(has_body, |d| {
                d.child(Self::guide_line(MACHINE_GUIDE_X, t, selector))
            })
            .children(body)
    }

    fn space_body(space_id: &str, body: Vec<AnyElement>, ghost: bool, t: &Theme) -> Div {
        let has_body = !body.is_empty();
        let selector = (!ghost).then(|| format!("agent-sidebar-space-guide-{space_id}"));
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .pl(px(SPACE_BODY_INSET))
            .when(has_body, |d| {
                d.child(Self::guide_line(SPACE_GUIDE_X, t, selector))
            })
            .children(body)
    }

    /// Wraps an actively animating collapsible body so expand/collapse reveals
    /// top-to-bottom on open and retracts bottom-to-top on close along the
    /// 220ms trapezoid curve without squishing inner rows.
    fn animated_body(
        body: Div,
        natural_height: f32,
        frame: motion::DisclosureFrame,
    ) -> AnyElement {
        if frame.animating && natural_height > 0. {
            let visible_h = (natural_height * frame.openness).max(0.);
            div()
                .w_full()
                .min_w_0()
                .h(px(visible_h))
                .overflow_hidden()
                .child(body.h(px(natural_height)).flex_shrink_0())
                .into_any_element()
        } else {
            body.into_any_element()
        }
    }

    /// A quiet heading inside a computer — a Space's name, or "Chats".
    #[allow(clippy::too_many_arguments)]
    fn render_heading(
        &self,
        key: &str,
        name: SharedString,
        place: Place,
        fold: Option<(bool, Summary, motion::DisclosureFrame)>,
        actions: Vec<AnyElement>,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let group = SharedString::from(if ghost {
            format!("agent-sidebar-ghost-heading-{key}")
        } else {
            format!("agent-sidebar-heading-{key}")
        });
        let renaming = (!ghost)
            .then(|| {
                place
                    .space
                    .as_ref()
                    .and_then(|s| {
                        self.renaming
                            .as_ref()
                            .filter(|(n, _)| *n == Naming::Space(s.clone()))
                    })
                    .map(|(_, input)| input.clone())
            })
            .flatten();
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
        let folded = fold.is_some_and(|(folded, _, _)| folded);
        let inline_count = fold
            .filter(|(folded, _, _)| *folded && renaming.is_none())
            .and_then(|(_, sum, _)| Self::count(sum.count, None, t));
        let chevron = fold.filter(|_| renaming.is_none()).map(|(_, _, frame)| {
            div()
                .flex_shrink_0()
                .when(!folded && !frame.animating, |d| {
                    d.invisible().group_hover(group.clone(), |s| s.visible())
                })
                .child(
                    Icon::new("chevron-right")
                        .rotate(frame.openness * std::f32::consts::FRAC_PI_2)
                        .with_size(px(11.))
                        .stroke(2.)
                        .color(t.subtle),
                )
        });
        let has_actions = !ghost && !actions.is_empty();
        let trailing_marks = fold
            .filter(|(folded, _, _)| *folded)
            .map(|(_, sum, _)| {
                let mark_key = if ghost {
                    format!("ghost-space-{key}")
                } else {
                    format!("space-{key}")
                };
                Self::folded_status_marks(sum, &mark_key, t)
            })
            .unwrap_or_default();
        let trailing = (!trailing_marks.is_empty()).then(|| {
            h_flex()
                .flex_shrink_0()
                .gap(px(6.))
                .items_center()
                .when(has_actions, |d| {
                    d.group_hover(group.clone(), |s| s.invisible())
                })
                .children(trailing_marks)
        });
        let selector = format!("agent-sidebar-heading-{key}");
        let fold_space = place.space.clone().filter(|_| !ghost && fold.is_some());
        let mut row = h_flex()
            .id(group.clone())
            .when(!ghost, |d| d.debug_selector(move || selector.clone()))
            .group(group.clone())
            .relative()
            .h(px(26.))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(4.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.subtle);
        if !ghost {
            row = row.when_some(fold_space.filter(|_| renaming.is_none()), |d, space| {
                d.cursor(theme::clickable_cursor())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.sessions.update(cx, |sessions, cx| {
                            sessions.fold_space(&space, !folded, cx)
                        });
                    }))
            });
        }
        div()
            .w_full()
            .pt(px(6.))
            .child(
                row.child(label)
                    .children(inline_count)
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
                    }),
            )
            .into_any_element()
    }

    fn space_heading_element(
        &self,
        space_id: &str,
        name: &str,
        machine: &Machine,
        folded: bool,
        summary: Summary,
        frame: motion::DisclosureFrame,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let place = Place {
            machine: machine.clone(),
            space: Some(space_id.to_owned()),
        };
        let actions = if ghost {
            Vec::new()
        } else {
            let (new_in, menu_for) = (space_id.to_owned(), space_id.to_owned());
            vec![
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-space-new-{space_id}")),
                    Icon::new("plus").small().stroke(1.8),
                )
                .label(tr("puppytwo.sidebar.newChatHere"))
                .no_tooltip()
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.new_session(Some(new_in.clone()), window, cx);
                }))
                .into_any_element(),
                RowActionButton::more(SharedString::from(format!(
                    "agent-sidebar-space-more-{space_id}"
                )))
                .label(tr("puppytwo.sidebar.more"))
                .no_tooltip()
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(MenuTarget::Space(menu_for.clone()), e.position(), cx);
                }))
                .into_any_element(),
            ]
        };
        let right_click = space_id.to_owned();
        div()
            .when(!ghost, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        s.open_menu(MenuTarget::Space(right_click.clone()), e.position, cx);
                    }),
                )
            })
            .child(self.render_heading(
                space_id,
                name.to_owned().into(),
                place,
                Some((folded, summary, frame)),
                actions,
                ghost,
                t,
                cx,
            ))
            .into_any_element()
    }

    fn empty_space_element(
        &self,
        _place: &Place,
        space_id: &str,
        ghost: bool,
        t: &Theme,
        _cx: &Context<Self>,
    ) -> AnyElement {
        let empty_id = if ghost {
            SharedString::from(format!("agent-sidebar-ghost-space-empty-{space_id}"))
        } else {
            SharedString::from(format!("agent-sidebar-space-empty-{space_id}"))
        };
        div()
            .id(empty_id)
            .h(px(SPACE_EMPTY_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .flex()
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(theme::alpha(t.subtle, 0.8))
            .child(tr("puppytwo.sidebar.dropHere"))
            .into_any_element()
    }

    fn empty_machine_element(
        &self,
        _machine: &Machine,
        empty_key: &str,
        ghost: bool,
        t: &Theme,
        _cx: &Context<Self>,
    ) -> AnyElement {
        let empty_id = if ghost {
            SharedString::from(format!("agent-sidebar-ghost-machine-empty-{empty_key}"))
        } else {
            SharedString::from(format!("agent-sidebar-machine-empty-{empty_key}"))
        };
        let empty_selector = format!("agent-sidebar-machine-empty-{empty_key}");
        div()
            .id(empty_id)
            .when(!ghost, |d| {
                d.debug_selector(move || empty_selector.clone())
            })
            .h(px(SPACE_EMPTY_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .flex()
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(theme::alpha(t.subtle, 0.78))
            .child(tr("puppytwo.sidebar.empty"))
            .into_any_element()
    }

    // ------------------------------------------------------------ animated-only body builders

    /// Renders a Space's children during a 220ms disclosure animation.
    #[allow(clippy::too_many_arguments)]
    fn render_animated_space_children(
        &self,
        s: &Sessions,
        space_id: &str,
        machine: &Machine,
        index: &mut usize,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (Vec<AnyElement>, f32) {
        let place = Place {
            machine: machine.clone(),
            space: Some(space_id.to_owned()),
        };
        let all = s.listed_rows(&place);
        let row_stride = theme::sidebar_stride();
        let mut children = Vec::new();
        let mut children_h = 0.;
        if all.is_empty() {
            children.push(self.empty_space_element(&place, space_id, ghost, t, cx));
            children_h += SPACE_EMPTY_HEIGHT;
        }
        for card in &all {
            children.push(self.render_row(s, card, &place, *index, ghost, t, cx));
            if !ghost {
                *index += 1;
            }
            children_h += row_stride;
        }
        (children, children_h)
    }

    /// Renders a computer's body during a 220ms machine disclosure animation.
    #[allow(clippy::too_many_arguments)]
    fn render_animated_machine_body(
        &self,
        s: &Sessions,
        machine: &Machine,
        chats_key: &str,
        index: &mut usize,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> (Vec<AnyElement>, f32) {
        let mut body = Vec::new();
        let mut height = 0.;
        let spaces: Vec<Space> = s.library().spaces_of(machine).cloned().collect();
        for space in &spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = s.listed_rows(&place);
            let folded = space.folded;
            let frame = self.motion.frame(&format!("space:{}", space.id), !folded);
            let heading = self.space_heading_element(
                &space.id,
                &space.name,
                &space.machine,
                folded,
                Self::summary(s, &all),
                frame,
                ghost,
                t,
                cx,
            );
            let mut block = v_flex().w_full().child(heading);
            let show_body = !folded || frame.closing_ghost;
            let mut space_h = SUBHEADING_HEIGHT;
            if show_body {
                let child_ghost = ghost || frame.closing_ghost;
                let (children, children_h) = self.render_animated_space_children(
                    s,
                    &space.id,
                    &space.machine,
                    index,
                    child_ghost,
                    t,
                    cx,
                );
                let visible_h = if frame.animating {
                    (children_h * frame.openness).max(0.)
                } else {
                    children_h
                };
                if !children.is_empty() {
                    let inner = Self::space_body(&space.id, children, child_ghost, t);
                    block = block.child(Self::animated_body(inner, children_h, frame));
                }
                space_h += visible_h;
            }
            body.push(block.into_any_element());
            height += space_h;
        }
        let shown_spaces = !body.is_empty();
        let loose = Place::loose(machine.clone());
        let cards = s.listed_rows(&loose);
        if !spaces.is_empty() {
            body.push(self.render_heading(
                chats_key,
                tr("puppytwo.sidebar.chats").into(),
                loose.clone(),
                None,
                Vec::new(),
                ghost,
                t,
                cx,
            ));
            height += SUBHEADING_HEIGHT;
        }
        let row_stride = theme::sidebar_stride();
        for card in &cards {
            body.push(self.render_row(s, card, &loose, *index, ghost, t, cx));
            if !ghost {
                *index += 1;
            }
            height += row_stride;
        }
        if !shown_spaces && cards.is_empty() {
            let empty_key = match machine {
                Machine::Local => "local",
                Machine::Cloud(id) | Machine::Remote(id) => id.as_str(),
            };
            body.push(self.empty_machine_element(machine, empty_key, ghost, t, cx));
            height += SPACE_EMPTY_HEIGHT;
        }
        (body, height)
    }

    // ------------------------------------------------------------ machine headings

    #[allow(clippy::too_many_arguments)]
    fn local_heading(
        &self,
        s: &Sessions,
        identity: &ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = if pinned { "pinned-local" } else { "local" };
        let is_folded = folded.is_some();
        let is_working = Self::machine_summary(s, &Machine::Local).running > 0;
        let count = folded.and_then(|sum| {
            Self::count(
                sum.count,
                (!pinned).then(|| format!("agent-sidebar-machine-count-{key}")),
                t,
            )
        });
        let trailing: Vec<AnyElement> = folded
            .map(|sum| Self::folded_status_marks(sum, &format!("machine-{key}"), t))
            .unwrap_or_default();
        let new_chat = div()
            .when(!pinned, |d| {
                d.debug_selector(|| "agent-sidebar-new-chat-local".into())
            })
            .child(
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-new-chat-{key}")),
                    Icon::new("plus").small().stroke(1.8),
                )
                .label(tr("puppytwo.sidebar.newChat"))
                .no_tooltip()
                .on_click(cx.listener(|s, _, window, cx| {
                    cx.stop_propagation();
                    s.new_local_chat(window, cx);
                })),
            )
            .into_any_element();
        let mark = ComputerMark::from_identity(identity)
            .size(MACHINE_MARK)
            .busy(is_working, format!("computer-busy-{key}"))
            .into_any_element();
        let display_name: SharedString = identity
            .name
            .clone()
            .unwrap_or_else(|| crate::app::agent_bench::this_machine_label().to_owned())
            .into();
        let on_toggle = cx.listener(|s, _, _, cx| {
            s.local_folded = !s.local_folded;
            s.mark_dirty(cx);
        });
        Self::machine_heading(
            key,
            mark,
            display_name,
            theme::sidebar_machine_name(identity.color, t.dark),
            count,
            Some((is_folded, frame)),
            on_toggle,
            trailing,
            vec![new_chat],
            t,
        )
        .when(!pinned, |d| {
            d.debug_selector(|| "agent-sidebar-machine".into())
        })
        .cursor(theme::clickable_cursor())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::LocalMachine, e.position, cx);
            }),
        )
        .on_click(cx.listener(|s, _, _, cx| {
            s.menu = None;
            s.customizing = None;
            cx.emit(AgentSidebarEvent::InspectComputer {
                machine: Machine::Local,
                surface: InspectComputerSurface::Files,
                new_chat: true,
            });
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn cloud_heading(
        &self,
        s: &Sessions,
        entry: &CloudEntry,
        identity: &ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let machine = Machine::Cloud(entry.id.clone());
        let is_folded = folded.is_some();
        let is_live = s.is_cloud_live(&entry.id, cx);
        let is_connecting = !is_live
            && (self.opening_cloud.as_deref() == Some(entry.id.as_str())
                || matches!(
                    s.cloud_state(&entry.id, cx),
                    CloudConnectionState::Connecting { .. }
                ));
        let summary = Self::machine_summary(s, &machine);
        let is_working = summary.running > 0;
        let key = if pinned {
            format!("pinned-{}", entry.id)
        } else {
            entry.id.clone()
        };
        let count = folded.and_then(|sum| {
            Self::count(
                sum.count,
                (!pinned).then(|| format!("agent-sidebar-machine-count-{key}")),
                t,
            )
        });
        let mut trailing: Vec<AnyElement> = Vec::new();
        if is_connecting {
            trailing.push(
                Spinner::new(
                    SharedString::from(format!("agent-sidebar-cloud-opening-{key}")),
                    theme::alpha(t.muted, 0.35),
                    t.text,
                )
                .into_any_element(),
            );
        } else if let Some(sum) = folded {
            trailing.extend(Self::folded_status_marks(
                sum,
                &format!("machine-{key}"),
                t,
            ));
        }
        let new_chat_id = entry.id.clone();
        let new_chat_selector = format!("agent-sidebar-cloud-new-{}", entry.id);
        let new_chat = div()
            .when(!pinned, |d| {
                d.debug_selector(move || new_chat_selector.clone())
            })
            .child(
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-cloud-new-{key}")),
                    Icon::new("plus").small().stroke(1.8),
                )
                .label(tr("puppytwo.sidebar.newChat"))
                .no_tooltip()
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.new_cloud_chat(new_chat_id.clone(), window, cx);
                })),
            )
            .into_any_element();
        let mark = ComputerMark::from_identity(identity)
            .size(MACHINE_MARK)
            .busy(is_working, format!("computer-busy-{key}"))
            .into_any_element();
        let display_name: SharedString = identity
            .name
            .clone()
            .unwrap_or_else(|| entry.name.clone())
            .into();
        let selector = format!("agent-sidebar-cloud-project-{}", entry.id);
        let arrive_alpha = if pinned {
            0.
        } else {
            self.arrival_alpha(&entry.id)
        };
        let (toggle_id, inspect_id, right_id) =
            (entry.id.clone(), entry.id.clone(), entry.id.clone());
        let on_toggle = cx.listener(move |s, _, _, cx| {
            s.toggle_cloud_project_folded(toggle_id.clone(), !is_folded, cx);
        });
        Self::machine_heading(
            &key,
            mark,
            display_name,
            theme::sidebar_machine_name(identity.color, t.dark),
            count,
            Some((is_folded, frame)),
            on_toggle,
            trailing,
            vec![new_chat],
            t,
        )
        .when(arrive_alpha > 0.005, |d| {
            d.rounded(px(7.)).bg(theme::alpha(t.text, arrive_alpha))
        })
        .when(!pinned, |d| d.debug_selector(move || selector.clone()))
        .cursor(theme::clickable_cursor())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::CloudMachine(right_id.clone()), e.position, cx);
            }),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.menu = None;
            s.customizing = None;
            cx.emit(AgentSidebarEvent::InspectComputer {
                machine: Machine::Cloud(inspect_id.clone()),
                surface: InspectComputerSurface::Files,
                new_chat: true,
            });
        }))
    }

    fn render_machine_heading_from_meta(
        &self,
        s: &Sessions,
        meta: &MachineMeta,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        match meta {
            MachineMeta::Local {
                identity,
                folded,
                frame,
            } => self.local_heading(s, identity, *folded, *frame, pinned, t, cx),
            MachineMeta::Cloud {
                entry,
                identity,
                folded,
                frame,
            } => self.cloud_heading(s, entry, identity, *folded, *frame, pinned, t, cx),
        }
    }

    pub(super) fn is_cloud_expanded(
        &self,
        s: &Sessions,
        project_id: &str,
        active_hosted: Option<&str>,
    ) -> bool {
        let is_active = active_hosted == Some(project_id);
        let machine_id = Machine::Cloud(project_id.to_owned());
        let holds_shown = s
            .shown()
            .and_then(|id| s.library().card(id))
            .is_some_and(|card| card.machine == machine_id);
        match self.cloud_folded.get(project_id) {
            Some(&folded) => !folded,
            None => is_active || holds_shown,
        }
    }

    pub(super) fn active_hosted_id(&self, s: &Sessions, cx: &App) -> Option<String> {
        #[cfg(feature = "dev-capture")]
        if let Some((_, active)) = &self.lab_cloud {
            return Some(active.clone());
        }
        s.hosted_project(cx)
    }

    /// Visible Cloud Computer entries in sidebar display order.
    pub(super) fn visible_cloud_entries(&self, s: &Sessions, cx: &App) -> Vec<CloudEntry> {
        #[cfg(feature = "dev-capture")]
        if let Some((entries, _)) = &self.lab_cloud {
            return entries.clone();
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
        entries
    }

    // ------------------------------------------------------------ layout sync

    /// Ensures the cached flat virtualized [`SidebarLayout`] and `ListState`
    /// are up to date. Skips all work while scrolling when nothing structural
    /// or animated changed.
    pub(super) fn ensure_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row_stride = theme::sidebar_stride();
        let heading_height = theme::control();
        if !self.layout_dirty
            && !self.motion.is_running()
            && (self.layout.row_stride - row_stride).abs() < 0.01
            && (self.layout.heading_height - heading_height).abs() < 0.01
        {
            return;
        }
        self.layout_dirty = false;

        let query_owned = self.query(cx);
        let query = query_owned.as_deref();
        let searching = query.is_some();
        let animate = !cx.reduce_motion();

        let (cloud_entries, active_hosted, motion_groups) = {
            let s = self.sessions.read(cx);
            let cloud_entries = self.visible_cloud_entries(s, cx);
            let active_hosted = self.active_hosted_id(s, cx);
            let mut groups: Vec<(String, bool)> =
                Vec::with_capacity(1 + cloud_entries.len() + s.library().spaces.len());
            groups.push(("machine:local".to_owned(), !self.local_folded));
            for entry in &cloud_entries {
                let open = self.is_cloud_expanded(s, &entry.id, active_hosted.as_deref());
                groups.push((format!("machine:{}", entry.id), open));
            }
            for space in &s.library().spaces {
                groups.push((format!("space:{}", space.id), !space.folded));
            }
            (cloud_entries, active_hosted, groups)
        };
        let refs: Vec<(&str, bool)> = motion_groups
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect();
        if self.motion.sync(&refs, searching, animate) {
            window.request_animation_frame();
        }

        let next_layout = {
            let s = self.sessions.read(cx);
            self.build_layout(
                s,
                &cloud_entries,
                active_hosted.as_deref(),
                query,
                row_stride,
                heading_height,
                cx,
            )
        };
        layout::sync_list_state(&self.list_state, &self.layout.row_keys, &next_layout.row_keys);
        self.layout = next_layout;
    }

    #[allow(clippy::too_many_arguments)]
    fn build_layout(
        &self,
        s: &Sessions,
        cloud_entries: &[CloudEntry],
        active_hosted: Option<&str>,
        query: Option<&str>,
        row_stride: f32,
        heading_height: f32,
        cx: &Context<Self>,
    ) -> SidebarLayout {
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|e| e.id.as_str()).collect();
        let identities = s.library().resolve_computer_identities(&cloud_ids);
        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);

        let mut builder = LayoutBuilder::new(row_stride, heading_height);
        let mut display_index = 0usize;
        let mut has_prev_block = false;

        // 1. This Mac block.
        {
            let machine = Machine::Local;
            let expanded = query.is_some() || !self.local_folded;
            let frame = self.motion.frame("machine:local", expanded);
            let matches_query = query.is_none()
                || self.machine_has_matching_content(s, &machine, query);
            if matches_query {
                let folded = (!expanded).then(|| Self::machine_summary(s, &machine));
                let machine_idx = builder.push_machine(MachineMeta::Local {
                    identity: local_identity,
                    folded,
                    frame,
                });
                let top_pad = TOP_PAD;
                let heading_top = builder.cursor_y() + top_pad;
                builder.push_row(
                    "machine:local".into(),
                    top_pad + heading_height,
                    SidebarRowKind::MachineHeading {
                        machine_idx,
                        top_pad,
                        first_cloud_section: false,
                    },
                );
                let open = self.append_machine_body(
                    &mut builder,
                    s,
                    &machine,
                    "local",
                    "chats",
                    expanded,
                    frame,
                    query,
                    &mut display_index,
                    row_stride,
                );
                builder.push_block(MachineBlockSpan {
                    machine_idx,
                    heading_top,
                    bottom: builder.cursor_y(),
                    open,
                });
                has_prev_block = true;
            }
        }

        // 2. Cloud Machines (or Loading / Retry status banner).
        let cloud_visible = {
            #[cfg(feature = "dev-capture")]
            let lab = self.lab_cloud.is_some();
            #[cfg(not(feature = "dev-capture"))]
            let lab = false;
            lab || active_hosted.is_some()
                || (crate::features::flags::cloud_enabled(&self.preferences, cx)
                    && matches!(user_account::state(cx), UserAccountState::SignedIn { .. }))
        };
        if cloud_visible {
            if cloud_entries.is_empty() {
                if query.is_none() {
                    let catalog = self.catalog.read(cx);
                    match &catalog.state {
                        CatalogState::Loading | CatalogState::Failed => {
                            let top_pad = if has_prev_block { MACHINE_GAP } else { TOP_PAD };
                            let failed = matches!(catalog.state, CatalogState::Failed);
                            builder.push_row(
                                if failed {
                                    "cloud:failed".into()
                                } else {
                                    "cloud:loading".into()
                                },
                                top_pad + heading_height,
                                SidebarRowKind::CloudStatusBanner { failed, top_pad },
                            );
                        }
                        CatalogState::Idle | CatalogState::Ready(_) => {}
                    }
                }
            } else {
                let mut first_cloud = true;
                for entry in cloud_entries {
                    let machine = Machine::Cloud(entry.id.clone());
                    let expanded = query.is_some()
                        || self.is_cloud_expanded(s, &entry.id, active_hosted);
                    let frame = self.motion.frame(&format!("machine:{}", entry.id), expanded);
                    let matches_query = query.is_none()
                        || self.machine_has_matching_content(s, &machine, query);
                    if !matches_query {
                        continue;
                    }
                    let fallback = ComputerIdentity::local_default();
                    let identity = identities.get(&entry.id).unwrap_or(&fallback).clone();
                    let folded = (!expanded).then(|| Self::machine_summary(s, &machine));
                    let machine_idx = builder.push_machine(MachineMeta::Cloud {
                        entry: entry.clone(),
                        identity,
                        folded,
                        frame,
                    });
                    let top_pad = if has_prev_block { MACHINE_GAP } else { TOP_PAD };
                    let heading_top = builder.cursor_y() + top_pad;
                    builder.push_row(
                        format!("machine:{}", entry.id),
                        top_pad + heading_height,
                        SidebarRowKind::MachineHeading {
                            machine_idx,
                            top_pad,
                            first_cloud_section: first_cloud,
                        },
                    );
                    first_cloud = false;
                    let chats_key = format!("cloud-chats-{}", entry.id);
                    let open = self.append_machine_body(
                        &mut builder,
                        s,
                        &machine,
                        &entry.id,
                        &chats_key,
                        expanded,
                        frame,
                        query,
                        &mut display_index,
                        row_stride,
                    );
                    builder.push_block(MachineBlockSpan {
                        machine_idx,
                        heading_top,
                        bottom: builder.cursor_y(),
                        open,
                    });
                    has_prev_block = true;
                }
            }
        }

        // 3. No-matches placeholder during search.
        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }

        // 4. Bottom breathing room.
        builder.push_row("list:bottom-pad".into(), BOTTOM_PAD, SidebarRowKind::BottomPad);

        builder.finish()
    }

    fn machine_has_matching_content(
        &self,
        s: &Sessions,
        machine: &Machine,
        query: Option<&str>,
    ) -> bool {
        let Some(q) = query else {
            return true;
        };
        for space in s.library().spaces_of(machine) {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            if s.listed_rows(&place)
                .iter()
                .any(|c| Self::card_matches(s, c, q))
            {
                return true;
            }
        }
        let loose = Place::loose(machine.clone());
        s.listed_rows(&loose)
            .iter()
            .any(|c| Self::card_matches(s, c, q))
    }

    fn measure_machine_body_height(&self, s: &Sessions, machine: &Machine, row_stride: f32) -> (f32, usize) {
        let mut h = 0.;
        let mut card_count = 0usize;
        let spaces: Vec<Space> = s.library().spaces_of(machine).cloned().collect();
        for space in &spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = s.listed_rows(&place);
            let folded = space.folded;
            let frame = self.motion.frame(&format!("space:{}", space.id), !folded);
            h += SUBHEADING_HEIGHT;
            if !folded || frame.closing_ghost {
                let children_h = if all.is_empty() {
                    SPACE_EMPTY_HEIGHT
                } else {
                    all.len() as f32 * row_stride
                };
                if !frame.closing_ghost {
                    card_count += all.len();
                }
                h += if frame.animating {
                    (children_h * frame.openness).max(0.)
                } else {
                    children_h
                };
            }
        }
        let loose = Place::loose(machine.clone());
        let cards = s.listed_rows(&loose);
        if !spaces.is_empty() {
            h += SUBHEADING_HEIGHT;
        }
        h += cards.len() as f32 * row_stride;
        card_count += cards.len();
        if spaces.is_empty() && cards.is_empty() {
            h += SPACE_EMPTY_HEIGHT;
        }
        (h, card_count)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_machine_body(
        &self,
        builder: &mut LayoutBuilder,
        s: &Sessions,
        machine: &Machine,
        machine_key: &str,
        chats_key: &str,
        expanded: bool,
        frame: motion::DisclosureFrame,
        query: Option<&str>,
        display_index: &mut usize,
        row_stride: f32,
    ) -> bool {
        if !expanded && !frame.closing_ghost {
            return false;
        }

        // During a 220ms computer expand/collapse transition, emit one clipped
        // animated row so disclosure motion stays smooth and uninterrupted.
        if frame.animating && query.is_none() {
            let (natural_height, live_cards) =
                self.measure_machine_body_height(s, machine, row_stride);
            let visible_h = (natural_height * frame.openness).max(0.);
            let start_index = *display_index;
            if !frame.closing_ghost {
                *display_index += live_cards;
            }
            if visible_h > 0. {
                builder.push_row(
                    format!("anim-machine:{machine_key}"),
                    visible_h,
                    SidebarRowKind::AnimatedMachineBody {
                        key: machine_key.to_owned(),
                        machine: machine.clone(),
                        chats_key: chats_key.to_owned(),
                        natural_height,
                        frame,
                        start_index,
                    },
                );
            }
            return expanded && live_cards > 0;
        }

        let body_start = builder.row_len();
        let spaces: Vec<Space> = s.library().spaces_of(machine).cloned().collect();
        let mut shown_spaces = false;

        for space in &spaces {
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
                continue;
            }
            shown_spaces = true;
            let folded = space.folded && query.is_none();
            let space_frame = self.motion.frame(&format!("space:{}", space.id), !folded);
            builder.push_row(
                format!("space-heading:{}", space.id),
                SUBHEADING_HEIGHT,
                SidebarRowKind::SpaceHeading {
                    space_id: space.id.clone(),
                    machine: space.machine.clone(),
                    name: space.name.clone(),
                    folded,
                    summary: Self::summary(s, &all),
                    frame: space_frame,
                },
            );
            let show_body = !folded || space_frame.closing_ghost;
            if !show_body {
                continue;
            }
            if space_frame.animating && query.is_none() {
                let natural_height = if all.is_empty() {
                    SPACE_EMPTY_HEIGHT
                } else {
                    all.len() as f32 * row_stride
                };
                let visible_h = (natural_height * space_frame.openness).max(0.);
                let start_index = *display_index;
                if !space_frame.closing_ghost {
                    *display_index += all.len();
                }
                if visible_h > 0. {
                    builder.push_row(
                        format!("anim-space:{}", space.id),
                        visible_h,
                        SidebarRowKind::AnimatedSpaceBody {
                            space_id: space.id.clone(),
                            machine: space.machine.clone(),
                            natural_height,
                            frame: space_frame,
                            start_index,
                        },
                    );
                }
            } else {
                let space_child_start = builder.row_len();
                if all.is_empty() {
                    builder.push_row(
                        format!("space-empty:{}", space.id),
                        SPACE_EMPTY_HEIGHT,
                        SidebarRowKind::EmptySpace {
                            place: place.clone(),
                            space_id: space.id.clone(),
                        },
                    );
                }
                for card in cards {
                    let idx = *display_index;
                    *display_index += 1;
                    builder.push_row(
                        format!("card:{}", card.id),
                        row_stride,
                        SidebarRowKind::Card {
                            card_id: card.id.clone(),
                            place: place.clone(),
                            display_index: idx,
                            in_space: true,
                        },
                    );
                }
                let space_child_end = builder.row_len();
                builder.mark_space_guides(space_child_start, space_child_end, &space.id);
            }
        }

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
            builder.push_row(
                format!("chats-heading:{chats_key}"),
                SUBHEADING_HEIGHT,
                SidebarRowKind::ChatsHeading {
                    machine: machine.clone(),
                    key: chats_key.to_owned(),
                },
            );
        }
        for card in &cards {
            let idx = *display_index;
            *display_index += 1;
            builder.push_row(
                format!("card:{}", card.id),
                row_stride,
                SidebarRowKind::Card {
                    card_id: card.id.clone(),
                    place: loose.clone(),
                    display_index: idx,
                    in_space: false,
                },
            );
        }
        let has_content = shown_spaces || !cards.is_empty();
        if !has_content && query.is_none() {
            builder.push_row(
                format!("machine-empty:{machine_key}"),
                SPACE_EMPTY_HEIGHT,
                SidebarRowKind::EmptyMachine {
                    machine: machine.clone(),
                    key: machine_key.to_owned(),
                },
            );
        }
        let body_end = builder.row_len();
        builder.mark_machine_guides(body_start, body_end, machine_key);
        has_content
    }

    // ------------------------------------------------------------ virtual row rendering

    /// Renders a single visible row requested by `gpui::list`. Only called for
    /// items currently inside the viewport (+ overdraw), never off-screen.
    pub(super) fn render_virtual_row(
        &self,
        index: usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.layout.rows.get(index) else {
            return div().into_any_element();
        };
        let s = self.sessions.read(cx);
        let content = self.render_row_kind(s, row, t, cx);
        let slide_y = self.drag.slides.offset(&row.key);
        let machine_guide_x = metric::SIDEBAR_ROW_LEFT_GAP + MACHINE_GUIDE_X;
        let space_guide_x = metric::SIDEBAR_ROW_LEFT_GAP + BODY_INSET + SPACE_GUIDE_X;
        div()
            .relative()
            .w_full()
            .min_w_0()
            .h(px(row.height))
            .when_some(row.machine_guide.as_ref(), |d, guide| {
                d.child(Self::guide_segment(machine_guide_x, guide, t))
            })
            .when_some(row.space_guide.as_ref(), |d, guide| {
                d.child(Self::guide_segment(space_guide_x, guide, t))
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .when(slide_y.abs() >= 0.25, |d| d.top(px(slide_y)))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_row_kind(
        &self,
        s: &Sessions,
        row: &SidebarRow,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let h_pad = |d: Div| {
            d.w_full()
                .min_w_0()
                .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
                .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
        };
        match &row.kind {
            SidebarRowKind::MachineHeading {
                machine_idx,
                top_pad,
                first_cloud_section,
            } => {
                let Some(meta) = self.layout.machines.get(*machine_idx) else {
                    return div().into_any_element();
                };
                h_pad(div())
                    .pt(px(*top_pad))
                    .when(*first_cloud_section, |d| {
                        d.debug_selector(|| "agent-sidebar-cloud-projects".into())
                    })
                    .child(self.render_machine_heading_from_meta(s, meta, false, t, cx))
                    .into_any_element()
            }
            SidebarRowKind::CloudStatusBanner { failed, top_pad } => {
                let cloud_mark = Icon::product(ProductIcon::Cloud)
                    .with_size(px(HEADING_GLYPH))
                    .stroke(1.7)
                    .color(t.subtle)
                    .into_any_element();
                let heading = if *failed {
                    Self::machine_heading(
                        "cloud-retry",
                        cloud_mark,
                        format!(
                            "{} · {}",
                            tr("cloud.home.location.cloud"),
                            tr("common.action.retry")
                        )
                        .into(),
                        theme::sidebar_machine_ink(t.dark),
                        None,
                        None,
                        |_, _, _| {},
                        Vec::new(),
                        Vec::new(),
                        t,
                    )
                    .debug_selector(|| "agent-sidebar-cloud-retry".into())
                    .cursor(theme::clickable_cursor())
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.menu = None;
                        cx.emit(AgentSidebarEvent::RefreshCloudCatalog);
                    }))
                } else {
                    Self::machine_heading(
                        "cloud-loading",
                        cloud_mark,
                        tr("cloud.home.loading").into(),
                        theme::sidebar_machine_ink(t.dark),
                        None,
                        None,
                        |_, _, _| {},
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
                    .debug_selector(|| "agent-sidebar-cloud-loading".into())
                };
                h_pad(div())
                    .pt(px(*top_pad))
                    .debug_selector(|| "agent-sidebar-cloud-projects".into())
                    .child(heading)
                    .into_any_element()
            }
            SidebarRowKind::SpaceHeading {
                space_id,
                machine,
                name,
                folded,
                summary,
                frame,
            } => h_pad(div())
                .child(
                    div().w_full().min_w_0().pl(px(BODY_INSET)).child(
                        self.space_heading_element(
                            space_id, name, machine, *folded, *summary, *frame, false, t, cx,
                        ),
                    ),
                )
                .into_any_element(),
            SidebarRowKind::ChatsHeading { machine, key } => h_pad(div())
                .child(
                    div().w_full().min_w_0().pl(px(BODY_INSET)).child(
                        self.render_heading(
                            key,
                            tr("puppytwo.sidebar.chats").into(),
                            Place::loose(machine.clone()),
                            None,
                            Vec::new(),
                            false,
                            t,
                            cx,
                        ),
                    ),
                )
                .into_any_element(),
            SidebarRowKind::Card {
                card_id,
                place,
                display_index,
                in_space,
            } => {
                let Some(card) = s.library().card(card_id) else {
                    return div().into_any_element();
                };
                let indent = if *in_space {
                    BODY_INSET + SPACE_BODY_INSET
                } else {
                    BODY_INSET
                };
                h_pad(div())
                    .child(div().w_full().min_w_0().pl(px(indent)).child(
                        self.render_row(s, card, place, *display_index, false, t, cx),
                    ))
                    .into_any_element()
            }
            SidebarRowKind::EmptySpace { place, space_id } => h_pad(div())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(BODY_INSET + SPACE_BODY_INSET))
                        .child(self.empty_space_element(place, space_id, false, t, cx)),
                )
                .into_any_element(),
            SidebarRowKind::EmptyMachine { machine, key } => h_pad(div())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(BODY_INSET))
                        .child(self.empty_machine_element(machine, key, false, t, cx)),
                )
                .into_any_element(),
            SidebarRowKind::AnimatedMachineBody {
                key,
                machine,
                chats_key,
                natural_height,
                frame,
                start_index,
            } => {
                let mut idx = *start_index;
                let (children, _) = self.render_animated_machine_body(
                    s,
                    machine,
                    chats_key,
                    &mut idx,
                    frame.closing_ghost,
                    t,
                    cx,
                );
                let body = Self::machine_body(key, children, frame.closing_ghost, t);
                h_pad(div())
                    .child(Self::animated_body(body, *natural_height, *frame))
                    .into_any_element()
            }
            SidebarRowKind::AnimatedSpaceBody {
                space_id,
                machine,
                natural_height,
                frame,
                start_index,
            } => {
                let mut idx = *start_index;
                let (children, _) = self.render_animated_space_children(
                    s,
                    space_id,
                    machine,
                    &mut idx,
                    frame.closing_ghost,
                    t,
                    cx,
                );
                let body = Self::space_body(space_id, children, frame.closing_ghost, t);
                h_pad(div())
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pl(px(BODY_INSET))
                            .child(Self::animated_body(body, *natural_height, *frame)),
                    )
                    .into_any_element()
            }
            SidebarRowKind::NoMatches => h_pad(div())
                .child(
                    div()
                        .id("agent-sidebar-no-matches")
                        .debug_selector(|| "agent-sidebar-no-matches".into())
                        .h(px(SEARCH_HEIGHT))
                        .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + 2.))
                        .flex()
                        .items_center()
                        .text_size(px(theme::ty().left.meta))
                        .text_color(t.subtle)
                        .child(tr("puppytwo.sidebar.noMatches")),
                )
                .into_any_element(),
            SidebarRowKind::BottomPad => div().w_full().h(px(BOTTOM_PAD)).into_any_element(),
        }
    }

    // ------------------------------------------------------------ sticky machine overlay

    /// Renders the sticky computer heading over the top of the virtualized
    /// list, computed synchronously from `ListState::logical_scroll_top()`.
    pub(super) fn render_pinned_overlay(
        &self,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (machine_idx, push) = self
            .layout
            .pinned_machine(self.list_state.logical_scroll_top())?;
        let meta = self.layout.machines.get(machine_idx)?;
        let s = self.sessions.read(cx);
        let heading = self.render_machine_heading_from_meta(s, meta, true, t, cx);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(theme::control()))
                .overflow_hidden()
                .child(
                    div()
                        .id("agent-sidebar-pinned")
                        .debug_selector(|| "agent-sidebar-pinned".into())
                        .absolute()
                        .top(px(push))
                        .left_0()
                        .right_0()
                        .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
                        .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                        .bg(t.sidebar)
                        .occlude()
                        .child(heading),
                )
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------ dev capture helpers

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
        self.mark_dirty(cx);
    }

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
        self.mark_dirty(cx);
    }
}
