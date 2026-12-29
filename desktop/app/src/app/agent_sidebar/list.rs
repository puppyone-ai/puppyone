//! The sidebar's virtualized list: builds the flat [`SidebarLayout`] only when
//! sidebar state changes, renders only the visible rows requested by
//! `gpui::list`, and paints the sticky computer heading directly from
//! `ListState::logical_scroll_top()` in the exact same frame (zero `canvas`
//! probes, zero 1-frame lag, zero top flicker).
use super::layout::{
    CardRowStyle, GuideCap, GuideLine, LayoutBuilder, MachineMeta, SHOW_MORE_HEIGHT,
    SidebarRow, SidebarRowKind, Summary,
};
use super::*;
use crate::app::command::Escape;
use crate::theme::visuals;
use po_ui_templates::sidebar::Source;

impl AgentSidebar {
    // ------------------------------------------------------------ search

    /// The search field's input, quiet: no frame, the meta size.
    pub(super) fn search_input(window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("puppytwo.sidebar.search"), false, 120, window, cx);
            input.appearance = false;
            input.submit_on_enter = true;
            input.prompt_text = Some((theme::ty().left.meta, theme::ty().left.line_height));
            input.placeholder_color = Some(|t| t.ink_faint());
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
        self.history = None;
        self.search_open = true;
        let focus = self.search.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        self.mark_dirty(cx);
    }

    /// Escape in the search: clear, hide the field, and restore the full list.
    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.clear(cx));
        self.search_open = false;
        window.blur(cx);
        self.mark_dirty(cx);
    }

    /// The words searched for, lower-cased; `None` while the field is closed or empty.
    pub(super) fn query(&self, cx: &App) -> Option<String> {
        if !self.search_open {
            return None;
        }
        let text = self.search.read(cx).text().trim().to_lowercase();
        (!text.is_empty()).then_some(text)
    }

    pub(super) fn card_matches(s: &Sessions, card: &Card, query: &str) -> bool {
        let hit = |text: &str| text.to_lowercase().contains(query);
        card.title().is_some_and(hit)
            || card.sessions.iter().any(|session| hit(&session.title))
            || card
                .space
                .as_deref()
                .and_then(|id| s.library().space(id))
                .is_some_and(|space| hit(&space.name))
    }

    /// Keyboard selection uses the same ordered rows as pointer selection.
    /// A matching title on another machine must never win a scoped search.
    fn open_first_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query(cx).is_none() {
            return;
        }
        self.ensure_layout(window, cx);
        let first = self.layout.rows.iter().find_map(|row| match &row.kind {
            SidebarRowKind::Card { card_id, .. } => Some(card_id.clone()),
            _ => None,
        });
        if let Some(id) = first {
            self.show_card(&id, None, window, cx);
        }
    }

    /// First-row `New chat` action (`ade-sidebar-new/v1.html`, Scheme A):
    /// aligned to the computer/card column, same height as a card row, with the
    /// `⌘T` shortcut revealed on hover only.
    pub(super) fn render_new_chat_row(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        use po_ui_templates::sidebar::Kind;
        let conventions = crate::platform::conventions::Conventions::current();
        let new_chat = self.nav_row(
            "agent-sidebar-new-thread",
            Icon::new("square-pen"),
            tr("puppytwo.sidebar.newChat"),
            format!("{}T", conventions.primary_modifier_symbol),
            false,
            cx.listener(|_, _, _, cx| cx.emit(AgentSidebarEvent::NewThread)),
            t,
        );
        let overview = (crate::features::flags::ade_overview_enabled(&self.preferences, cx)
            && !self.layout.mode.rail
            && !self.view.layout.contains(Kind::ComputerGrid))
        .then(|| {
            self.nav_row(
                "agent-sidebar-overview",
                Icon::product(ProductIcon::Computers),
                tr("ade.overview.title"),
                format!("{}S", conventions.alt_modifier_symbol),
                self.overview,
                cx.listener(|_, _, _, cx| cx.emit(AgentSidebarEvent::ToggleOverview)),
                t,
            )
        });
        v_flex()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .pl(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .pt(px(visuals::spacing().micro))
            .pb(px(visuals::spacing().tight))
            .children(overview)
            .child(new_chat)
            .into_any_element()
    }

    /// One action row in the sidebar's own row style, shortcut on hover.
    #[allow(clippy::too_many_arguments)]
    fn nav_row(
        &self,
        id: &'static str,
        icon: Icon,
        label: &'static str,
        shortcut: String,
        selected: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        t: &Theme,
    ) -> Stateful<Div> {
        let group = SharedString::from(format!("{id}-row"));
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .group(group.clone())
            .w_full()
            .min_w_0()
            .h(px(theme::control()))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(AVATAR_GAP))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::conversation_size()))
            .line_height(px(theme::ty().left.line_height))
            .font_weight(FontWeight::NORMAL)
            .text_color(if selected { t.text } else { t.sidebar_text })
            .when(selected, |d| d.bg(theme::sidebar_nav_row_bg(true, true, t)))
            .cursor(theme::clickable_cursor())
            .hover({
                let bg = t.hover;
                let fg = t.text;
                move |s| s.bg(bg).text_color(fg)
            })
            .on_click(on_click)
            .child(
                div()
                    .size(px(AVATAR))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        icon.with_size(px(ROW_MARK))
                            .stroke(visuals::sidebar().action_stroke)
                            .color(if selected { t.text } else { t.muted })
                            .group_hover_color(group.clone(), t.text),
                    ),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.ink_tertiary())
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(shortcut),
            )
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
            .mt(px(visuals::spacing().micro))
            .mb(px(visuals::spacing().tight))
            .h(px(SEARCH_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + 2.))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(visuals::spacing().tight))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .bg(theme::alpha(t.hover, visuals::tints().sidebar_search))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.ink_tertiary())
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|s, _, window, cx| s.focus_search(window, cx)))
            .on_action(cx.listener(|s, _: &Escape, window, cx| s.clear_search(window, cx)))
            .child(
                Icon::new("search")
                    .with_size(px(HEADING_GLYPH - 1.))
                    .stroke(visuals::sidebar().action_stroke)
                    .color(t.ink_tertiary()),
            )
            .child(div().flex_1().min_w_0().child(self.search.clone()))
            .when(empty, |d| d.child(div().flex_shrink_0().child(shortcut)))
            .into_any_element()
    }

    // ------------------------------------------------------------ headings

    /// `cards`' total count, most pressing mark, and per-status counts of those listed.
    pub(super) fn summary<'a>(s: &Sessions, cards: impl IntoIterator<Item = &'a Card>) -> Summary {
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
            (Mark::Running, "running", sum.running, t.ink_tertiary()),
            (Mark::Waiting, "waiting", sum.waiting, t.accent),
            (Mark::Failed, "failed", sum.failed, t.danger),
            (Mark::Unread, "unread", sum.unread, t.ink_tertiary()),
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
                    .gap(px(visuals::spacing().mark))
                    .text_size(px(theme::ty().left.meta))
                    .when_some(
                        visuals::conversation().filter(|_| mark == Mark::Unread),
                        |d, ty| d.text_size(px(ty.unread)),
                    )
                    .font_weight(FontWeight::NORMAL)
                    .text_color(color)
                    .child(Self::status_mark(mark, &format!("{key}-{slug}"), 15.))
                    .child(count.to_string())
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn machine_summary(s: &Sessions, machine: &Machine) -> Summary {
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
                .text_color(t.ink_tertiary())
                .child(count.to_string())
                .into_any_element()
        })
    }

    /// A computer's heading, the list's outer group, set as an avatar heads
    /// a run of messages.
    #[allow(clippy::too_many_arguments)]
    fn machine_heading(
        key: &str,
        mark: Option<AnyElement>,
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
        let has_mark = mark.is_some();
        let morph = has_mark && disclosure.is_some();

        let (mark_slot, chevron) = if morph {
            let (_, frame) = disclosure.expect("checked above");
            let mark = mark.expect("checked above");
            let selector = format!("agent-sidebar-machine-chevron-{key}");
            let mark_sel = format!("agent-sidebar-machine-mark-{key}");
            let chevron_hover = t.selected;
            let overhang = (metric::TREE_ROW_ACTION_SIZE - AVATAR) / 2.;
            let slot = div()
                .relative()
                .size(px(AVATAR))
                .flex_shrink_0()
                .child(
                    div()
                        .debug_selector(move || mark_sel.clone())
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .group_hover(group.clone(), |s| s.invisible())
                        .child(mark),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "agent-sidebar-machine-chevron-btn-{key}"
                        )))
                        .debug_selector(move || selector.clone())
                        .absolute()
                        .left(px(-overhang))
                        .top(px(-overhang))
                        .size(px(metric::TREE_ROW_ACTION_SIZE))
                        .rounded(px(metric::CONTROL_RADIUS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(chevron_hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            on_toggle(event, window, cx);
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover(group.clone(), |s| s.visible())
                                .child(
                                    Icon::new("chevron-right")
                                        .rotate(frame.openness * std::f32::consts::FRAC_PI_2)
                                        .small()
                                        .stroke(visuals::sidebar().action_stroke)
                                        .color(t.muted)
                                        .group_hover_color(group.clone(), t.text),
                                ),
                        ),
                )
                .into_any_element();
            (Some(slot), None)
        } else {
            let slot = mark.map(|mark| {
                let mark_sel = format!("agent-sidebar-machine-mark-{key}");
                div()
                    .debug_selector(move || mark_sel.clone())
                    .size(px(AVATAR))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark)
                    .into_any_element()
            });
            let chevron = disclosure.map(|(is_folded, frame)| {
                let selector = format!("agent-sidebar-machine-chevron-{key}");
                let chevron_hover = t.selected;
                div()
                    .id(SharedString::from(format!(
                        "agent-sidebar-machine-chevron-btn-{key}"
                    )))
                    .debug_selector(move || selector.clone())
                    .flex_shrink_0()
                    .size(px(metric::TREE_ROW_ACTION_SIZE))
                    .rounded(px(metric::CONTROL_RADIUS))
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
                            .small()
                            .stroke(visuals::sidebar().action_stroke)
                            .color(t.ink_tertiary())
                            .group_hover_color(group.clone(), t.muted),
                    )
            });
            (slot, chevron)
        };

        let action_reserve = actions.len() as f32 * metric::TREE_ROW_ACTION_SIZE
            + actions.len().saturating_sub(1) as f32 * metric::TREE_ROW_ACTION_GAP;
        let row_hover = t.hover;
        h_flex()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .h(px(theme::control()))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT
                + if has_mark {
                    AVATAR_INSET
                } else {
                    SECTION_ICON_ALIGN_INSET
                }))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(AVATAR_GAP))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .hover(move |s| s.bg(row_hover))
            .text_size(px(theme::ty().left.content))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .children(mark_slot)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .when(has_actions && trailing.is_empty(), |d| {
                        d.group_hover(group.clone(), move |s| s.pr(px(action_reserve)))
                    })
                    .child(div().min_w_0().truncate().child(name))
                    .children(count)
                    .children(chevron),
            )
            .when(!trailing.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap(px(visuals::spacing().inline))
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
                        .right(px(metric::TREE_ROW_ACTION_INSET))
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
    fn animated_body(body: Div, natural_height: f32, frame: motion::DisclosureFrame) -> AnyElement {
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

    /// Only the group name takes the chat title size. Counts, parent paths
    /// and actions keep their own type, even when the name is truncated.
    pub(super) fn group_label(&self, name: impl IntoElement, t: &Theme) -> Div {
        div()
            .min_w_0()
            .truncate()
            .when(self.layout.mode.group_heading.is_some(), |d| {
                d.text_size(px(theme::conversation_size()))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.muted)
            })
            .child(name)
    }

    pub(super) fn new_group_button(
        &self,
        machine: Machine,
        group: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = format!("agent-sidebar-new-group-{machine:?}");
        div()
            .debug_selector(|| "agent-sidebar-new-group".into())
            .child(
                RowActionButton::new(
                    SharedString::from(id),
                    Icon::new("plus")
                        .small()
                        .stroke(visuals::sidebar().action_stroke),
                )
                .reveal_on_group_hover(group)
                .label(tr("puppytwo.sidebar.newSpace"))
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.new_space(machine.clone(), None, window, cx)
                })),
            )
            .into_any_element()
    }

    /// Keep the fold state visible even when the pointer leaves the heading.
    pub(super) fn group_disclosure(
        group: SharedString,
        label: impl Into<SharedString>,
        folded: bool,
        frame: motion::DisclosureFrame,
        size: f32,
        ink: Rgba,
    ) -> gpui_base::Button {
        gpui_base::Button::new(SharedString::from(format!("group-toggle-{group}")))
            .accessibility_label(label)
            .aria_expanded(!folded)
            .flex_shrink_0()
            .child(
                Icon::new("chevron-right")
                    .rotate(frame.openness * std::f32::consts::FRAC_PI_2)
                    .with_size(px(size))
                    .stroke(visuals::sidebar().disclosure_stroke)
                    .color(ink),
            )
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
            None => self.group_label(name.clone(), t).into_any_element(),
        };
        let folded = fold.is_some_and(|(folded, _, _)| folded);
        let inline_count = fold
            .filter(|(folded, _, _)| *folded && renaming.is_none())
            .and_then(|(_, sum, _)| Self::count(sum.count, None, t));
        let toggle = place
            .space
            .clone()
            .filter(|_| !ghost && fold.is_some() && renaming.is_none())
            .map(|space| {
                move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    cx.stop_propagation();
                    this.sessions
                        .update(cx, |s, cx| s.fold_session_group(&space, !folded, cx));
                }
            });
        let chevron = fold.filter(|_| renaming.is_none()).map(|(_, _, frame)| {
            Self::group_disclosure(
                group.clone(),
                name,
                folded,
                frame,
                visuals::sidebar().detail_icon,
                t.ink_tertiary(),
            )
            .focusable(toggle.is_some())
            .when_some(toggle.clone(), |d, toggle| d.on_click(cx.listener(toggle)))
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
                .gap(px(visuals::spacing().inline))
                .items_center()
                .when(has_actions, |d| {
                    d.group_hover(group.clone(), |s| s.invisible())
                })
                .children(trailing_marks)
        });
        let selector = format!("agent-sidebar-heading-{key}");
        let metrics = self
            .layout
            .mode
            .group_heading
            .filter(|_| place.space.is_some());
        // The grouped frame has already reserved its top margin. A compact
        // subheading instead shares a fixed row between top inset and label.
        let top = if metrics.is_some() {
            0.
        } else {
            visuals::spacing()
                .inline
                .min((SUBHEADING_HEIGHT - theme::ty().left.meta).max(0.))
        };
        let row = h_flex()
            .id(group.clone())
            .when(!ghost, |d| d.debug_selector(move || selector.clone()))
            .group(group.clone())
            .relative()
            .h(px(metrics.map_or(SUBHEADING_HEIGHT - top, |h| h.height)))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(visuals::spacing().tight))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.ink_tertiary())
            .when_some(metrics, |d, h| d.pl(px(h.padding)))
            .when_some(toggle, |d, toggle| {
                d.cursor(theme::clickable_cursor())
                    .on_click(cx.listener(toggle))
            });
        div()
            .w_full()
            .pt(px(top))
            .child(
                row.children(chevron)
                    .child(label)
                    .children(inline_count)
                    .child(div().flex_1())
                    .children(trailing)
                    .when(
                        !ghost
                            && place.space.is_none()
                            && !place.machine.is_remote()
                            && !self.search_open,
                        |d| {
                            d.child(self.new_group_button(place.machine.clone(), group.clone(), cx))
                        },
                    )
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

    #[allow(clippy::too_many_arguments)]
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
                    Icon::new("plus")
                        .small()
                        .stroke(visuals::sidebar().action_stroke),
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
            .text_color(t.ink_tertiary())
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
            .when(!ghost, |d| d.debug_selector(move || empty_selector.clone()))
            .h(px(SPACE_EMPTY_HEIGHT))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .flex()
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.meta))
            .text_color(t.ink_tertiary())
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
        let all = self.visible_rows(s, &place);
        let row_stride = self.card_stride(false);
        let mut children = Vec::new();
        let mut children_h = 0.;
        if all.is_empty() {
            children.push(self.empty_space_element(&place, space_id, ghost, t, cx));
            children_h += SPACE_EMPTY_HEIGHT;
        }
        for card in &all {
            children.push(self.render_card_row(
                s,
                card,
                None,
                *index,
                CardRowStyle::Standard,
                None,
                ghost,
                t,
                cx,
            ));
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
        let spaces: Vec<SessionGroup> = s.library().session_groups_of(machine).cloned().collect();
        for space in &spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = self.visible_rows(s, &place);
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
        let cards = self.visible_rows(s, &loose);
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
        let row_stride = self.card_stride(false);
        for card in &cards {
            body.push(self.render_card_row(
                s,
                card,
                None,
                *index,
                CardRowStyle::Standard,
                None,
                ghost,
                t,
                cx,
            ));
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
        let trailing = folded
            .map(|sum| Self::folded_status_marks(sum, &format!("machine-{key}"), t))
            .unwrap_or_default();
        let new_chat = div()
            .when(!pinned, |d| {
                d.debug_selector(|| "agent-sidebar-new-chat-local".into())
            })
            .child(
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-new-chat-{key}")),
                    Icon::new("plus")
                        .small()
                        .stroke(visuals::sidebar().action_stroke),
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
            Some(mark),
            display_name,
            t.ink_secondary(),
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
                surface: InspectComputerSurface::Switch,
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
                    theme::alpha(t.muted, visuals::tints().spinner_track),
                    t.text,
                )
                .into_any_element(),
            );
        } else if let Some(sum) = folded {
            trailing.extend(Self::folded_status_marks(sum, &format!("machine-{key}"), t));
        }
        let more_id = entry.id.clone();
        let more_selector = format!("agent-sidebar-cloud-more-{}", entry.id);
        let more_action = div()
            .when(!pinned, |d| d.debug_selector(move || more_selector.clone()))
            .child(
                RowActionButton::more(SharedString::from(format!(
                    "agent-sidebar-cloud-more-{key}"
                )))
                .label(tr("puppytwo.sidebar.more"))
                .no_tooltip()
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(MenuTarget::CloudMachine(more_id.clone()), e.position(), cx);
                })),
            )
            .into_any_element();
        let new_chat_id = entry.id.clone();
        let new_chat_selector = format!("agent-sidebar-cloud-new-{}", entry.id);
        let new_chat = div()
            .when(!pinned, |d| {
                d.debug_selector(move || new_chat_selector.clone())
            })
            .child(
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-cloud-new-{key}")),
                    Icon::new("plus")
                        .small()
                        .stroke(visuals::sidebar().action_stroke),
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
            Some(mark),
            display_name,
            t.ink_secondary(),
            count,
            Some((is_folded, frame)),
            on_toggle,
            trailing,
            vec![more_action, new_chat],
            t,
        )
        .when(arrive_alpha > 0.005, |d| {
            d.rounded(px(visuals::corners().field))
                .bg(theme::alpha(t.text, arrive_alpha))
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
                surface: InspectComputerSurface::Switch,
            });
        }))
    }

    /// Non-clickable loading heading shown while a newly created Cloud Machine
    /// is still provisioning (before reaching `CloudConnectionState::Live`).
    #[allow(clippy::too_many_arguments)]
    fn render_creating_machine_heading(
        &self,
        key_base: &str,
        display_name: SharedString,
        identity: &ComputerIdentity,
        section_style: bool,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let prefix = if section_style {
            if pinned {
                "pinned-section-creating"
            } else {
                "section-creating"
            }
        } else if pinned {
            "pinned-creating"
        } else {
            "creating"
        };
        let id = SharedString::from(format!("agent-sidebar-{prefix}-{key_base}"));
        let selector = format!("agent-sidebar-creating-{key_base}");
        let badge_selector = format!("agent-sidebar-creating-badge-{key_base}");
        let show_mark = !section_style || !self.hide_computer_logo(cx);
        let mark_slot = show_mark.then(|| {
            div()
                .size(px(AVATAR))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.55)
                .child(
                    ComputerMark::from_identity(identity)
                        .size(MACHINE_MARK)
                        .still(true),
                )
        });
        let badge = tr("ade.newMachine.creatingBadge");
        let tip = format!("{display_name} · {badge}");
        let row_height = if section_style {
            layout::section_heading_height()
        } else {
            theme::control()
        };
        let row_hover = t.hover;
        h_flex()
            .id(id)
            .when(!pinned, |d| d.debug_selector(move || selector.clone()))
            .flex_shrink_0()
            .h(px(row_height))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT
                + if show_mark {
                    AVATAR_INSET
                } else {
                    SECTION_ICON_ALIGN_INSET
                }))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(AVATAR_GAP))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .text_size(px(theme::ty().left.content))
            .font_weight(if section_style {
                FontWeight::MEDIUM
            } else {
                FontWeight::SEMIBOLD
            })
            .text_color(t.muted)
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(row_hover))
            .tooltip(tooltip(tip))
            .on_click(cx.listener(|s, _, _, cx| {
                s.menu = None;
                cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
            }))
            .children(mark_slot)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .opacity(0.75)
                    .child(display_name),
            )
            .child(
                h_flex()
                    .when(!pinned, |d| {
                        d.debug_selector(move || badge_selector.clone())
                    })
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .child(Spinner::new(
                        SharedString::from(format!(
                            "agent-sidebar-creating-spinner-{prefix}-{key_base}"
                        )),
                        theme::alpha(t.muted, visuals::tints().spinner_track),
                        t.text,
                    ))
                    .child(
                        div()
                            .text_size(px(theme::ty().left.meta))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.ink_tertiary())
                            .child(badge),
                    ),
            )
    }

    /// Heading for another physical computer (`Machine::Remote(device_id)`).
    #[allow(clippy::too_many_arguments)]
    fn remote_heading(
        &self,
        s: &Sessions,
        device_id: &str,
        display_name: SharedString,
        online: bool,
        muted: bool,
        can_chat: bool,
        identity: &ComputerIdentity,
        folded: Option<Summary>,
        frame: motion::DisclosureFrame,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let machine = Machine::Remote(device_id.to_owned());
        let is_folded = folded.is_some();
        let summary = Self::machine_summary(s, &machine);
        let is_working = summary.running > 0;
        let key = if pinned {
            format!("pinned-remote-{device_id}")
        } else {
            format!("remote-{device_id}")
        };
        let count = folded.and_then(|sum| {
            Self::count(
                sum.count,
                (!pinned).then(|| format!("agent-sidebar-machine-count-{key}")),
                t,
            )
        });
        let mut trailing: Vec<AnyElement> = Vec::new();
        if muted {
            trailing.push(
                Icon::new("bell-off")
                    .with_size(px(visuals::sidebar().muted_icon))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(t.ink_tertiary())
                    .into_any_element(),
            );
        }
        if !online {
            trailing.push(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.ink_tertiary())
                    .child(tr("hosts.catalog.offline"))
                    .into_any_element(),
            );
        } else if let Some(sum) = folded {
            trailing.extend(Self::folded_status_marks(sum, &format!("machine-{key}"), t));
        }
        let mut actions: Vec<AnyElement> = Vec::new();
        if can_chat {
            let new_id = device_id.to_owned();
            actions.push(
                RowActionButton::new(
                    SharedString::from(format!("agent-sidebar-remote-new-{key}")),
                    Icon::new("plus")
                        .small()
                        .stroke(visuals::sidebar().action_stroke),
                )
                .label(tr("puppytwo.sidebar.newChat"))
                .no_tooltip()
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.new_remote_chat(new_id.clone(), window, cx);
                }))
                .into_any_element(),
            );
        }
        let mark = ComputerMark::from_identity(identity)
            .size(MACHINE_MARK)
            .busy(is_working, format!("computer-busy-{key}"))
            .into_any_element();
        let toggle_id = device_id.to_owned();
        let inspect_id = device_id.to_owned();
        let right_id = device_id.to_owned();
        let selector = format!("agent-sidebar-remote-machine-{device_id}");
        let on_toggle = cx.listener(move |s, _, _, cx| {
            s.toggle_remote_device_folded(toggle_id.clone(), !is_folded, cx);
        });
        Self::machine_heading(
            &key,
            Some(mark),
            display_name,
            if online {
                t.ink_secondary()
            } else {
                t.ink_tertiary()
            },
            count,
            Some((is_folded, frame)),
            on_toggle,
            trailing,
            actions,
            t,
        )
        .when(!pinned, |d| d.debug_selector(move || selector.clone()))
        .cursor(theme::clickable_cursor())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::RemoteMachine(right_id.clone()), e.position, cx);
            }),
        )
        .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
            s.choose_remote_project(&inspect_id, e.position(), cx);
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
            MachineMeta::Remote {
                device_id,
                display_name,
                online,
                muted,
                can_chat,
                identity,
                folded,
                frame,
            } => self.remote_heading(
                s,
                device_id,
                display_name.clone(),
                *online,
                *muted,
                *can_chat,
                identity,
                *folded,
                *frame,
                pinned,
                t,
                cx,
            ),
            MachineMeta::Creating {
                key,
                display_name,
                identity,
            } => self.render_creating_machine_heading(
                key,
                display_name.clone(),
                identity,
                false,
                pinned,
                t,
                cx,
            ),
        }
    }

    /// Clean computer section heading for `MachineSections` (E) and
    /// `TwoLine` (E2): reuses the exact existing `ComputerMark`, color,
    /// context menu, inspect click, and hover `+` action without tree guide
    /// lines or sleeping/live text badges.
    fn render_section_machine_heading(
        &self,
        s: &Sessions,
        meta: &MachineMeta,
        connecting: bool,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if let MachineMeta::Creating {
            key,
            display_name,
            identity,
        } = meta
        {
            return self.render_creating_machine_heading(
                key,
                display_name.clone(),
                identity,
                true,
                pinned,
                t,
                cx,
            );
        }
        let (key_base, machine, identity, display_name, folded, frame) = match meta {
            MachineMeta::Local {
                identity,
                folded,
                frame,
            } => {
                let name: SharedString = identity
                    .name
                    .clone()
                    .unwrap_or_else(|| crate::app::agent_bench::this_machine_label().to_owned())
                    .into();
                (
                    "local".to_owned(),
                    Machine::Local,
                    identity,
                    name,
                    *folded,
                    *frame,
                )
            }
            MachineMeta::Cloud {
                entry,
                identity,
                folded,
                frame,
            } => {
                let name: SharedString = identity
                    .name
                    .clone()
                    .unwrap_or_else(|| entry.name.clone())
                    .into();
                (
                    entry.id.clone(),
                    Machine::Cloud(entry.id.clone()),
                    identity,
                    name,
                    *folded,
                    *frame,
                )
            }
            MachineMeta::Remote {
                device_id,
                display_name,
                identity,
                folded,
                frame,
                ..
            } => (
                device_id.clone(),
                Machine::Remote(device_id.clone()),
                identity,
                display_name.clone(),
                *folded,
                *frame,
            ),
            MachineMeta::Creating { .. } => unreachable!("handled above"),
        };
        let key = if pinned {
            format!("pinned-section-{key_base}")
        } else {
            format!("section-{key_base}")
        };
        let is_folded = folded.is_some();
        let summary = Self::machine_summary(s, &machine);
        let is_working = summary.running > 0;
        let count = folded.and_then(|sum| {
            Self::count(
                sum.count,
                (!pinned).then(|| format!("agent-sidebar-machine-count-{key}")),
                t,
            )
        });

        let mut trailing: Vec<AnyElement> = Vec::new();
        if connecting {
            trailing.push(
                Spinner::new(
                    SharedString::from(format!("agent-sidebar-section-opening-{key}")),
                    theme::alpha(t.muted, visuals::tints().spinner_track),
                    t.text,
                )
                .into_any_element(),
            );
        } else if let Some(sum) = folded {
            trailing.extend(Self::folded_status_marks(sum, &format!("section-{key}"), t));
        }

        let new_machine = machine.clone();
        let menu_target = match &machine {
            Machine::Cloud(pid) => MenuTarget::CloudMachine(pid.clone()),
            Machine::Remote(did) => MenuTarget::RemoteMachine(did.clone()),
            Machine::Local => MenuTarget::LocalMachine,
        };
        let more_target = menu_target.clone();
        let more_action = RowActionButton::more(SharedString::from(format!(
            "agent-sidebar-section-more-{key}"
        )))
        .label(tr("puppytwo.sidebar.more"))
        .no_tooltip()
        .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
            cx.stop_propagation();
            s.open_menu(more_target.clone(), e.position(), cx);
        }))
        .into_any_element();
        let new_chat = RowActionButton::new(
            SharedString::from(format!("agent-sidebar-section-new-{key}")),
            Icon::new("plus")
                .small()
                .stroke(visuals::sidebar().action_stroke),
        )
        .label(tr("puppytwo.sidebar.newChat"))
        .no_tooltip()
        .on_click(cx.listener(move |s, _, window, cx| {
            cx.stop_propagation();
            match &new_machine {
                Machine::Cloud(pid) => s.new_cloud_chat(pid.clone(), window, cx),
                Machine::Remote(did) => s.new_remote_chat(did.clone(), window, cx),
                Machine::Local => s.new_local_chat(window, cx),
            }
        }))
        .into_any_element();

        let mark = (!self.hide_computer_logo(cx)).then(|| {
            ComputerMark::from_identity(identity)
                .size(MACHINE_MARK)
                .busy(is_working, format!("computer-busy-{key}"))
                .into_any_element()
        });
        let toggle_machine = machine.clone();
        let on_toggle = cx.listener(move |s, _, _, cx| match &toggle_machine {
            Machine::Cloud(pid) => s.toggle_cloud_project_folded(pid.clone(), !is_folded, cx),
            Machine::Remote(did) => s.toggle_remote_device_folded(did.clone(), !is_folded, cx),
            Machine::Local => {
                s.local_folded = !s.local_folded;
                s.mark_dirty(cx);
            }
        });
        let inspect_machine = machine.clone();
        let selector = format!("agent-sidebar-section-heading-{key_base}");
        let arrive_alpha = match &machine {
            Machine::Cloud(pid) if !pinned => self.arrival_alpha(pid),
            _ => 0.,
        };
        Self::machine_heading(
            &key,
            mark,
            display_name,
            if self.overview {
                t.ink_tertiary()
            } else {
                t.ink_secondary()
            },
            count,
            (!self.overview).then_some((is_folded, frame)),
            on_toggle,
            trailing,
            vec![more_action, new_chat],
            t,
        )
        .h(px(layout::section_heading_height()))
        .font_weight(FontWeight::MEDIUM)
        .when(arrive_alpha > 0.005, |d| {
            d.rounded(px(visuals::corners().field))
                .bg(theme::alpha(t.text, arrive_alpha))
        })
        .when(!pinned, |d| d.debug_selector(move || selector.clone()))
        .cursor(theme::clickable_cursor())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(menu_target.clone(), e.position, cx);
            }),
        )
        .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
            s.menu = None;
            s.customizing = None;
            if s.overview {
                cx.emit(AgentSidebarEvent::EnterComputer(inspect_machine.clone()));
                return;
            }
            if let Machine::Remote(ref dev_id) = inspect_machine {
                s.choose_remote_project(dev_id, e.position(), cx);
                return;
            }
            cx.emit(AgentSidebarEvent::InspectComputer {
                machine: inspect_machine.clone(),
                surface: InspectComputerSurface::Switch,
            });
        }))
    }

    /// The preview's toggle without words (`ade-sidebar-redesign`): three
    /// small dots while cards are hidden, a small up chevron once they show;
    /// what it does is in its tooltip.
    fn render_show_more_row(
        &self,
        machine_key: &str,
        expanded: bool,
        hidden_count: usize,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = if expanded {
            tr("puppytwo.sidebar.showLess").to_owned()
        } else {
            tf(
                "puppytwo.sidebar.showMoreCount",
                &[("count", Arg::Number(hidden_count as i64))],
            )
        };
        let toggle_key = machine_key.to_owned();
        let selector = format!("agent-sidebar-show-more-{machine_key}");
        let group = SharedString::from(format!("agent-sidebar-show-more-group-{machine_key}"));
        let hover_bg = t.hover;
        let text_inset = if self.layout.mode.two_line && self.hide_computer_logo(cx) {
            metric::SIDEBAR_ROW_CONTENT_LEFT
                + SECTION_ICON_ALIGN_INSET
                + TWO_LINE_COMPACT_DOT_SLOT
                + TWO_LINE_COMPACT_GAP
        } else {
            metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET + AVATAR + AVATAR_GAP
        };
        let glyph = if expanded {
            Icon::new("chevron-up")
                .small()
                .stroke(visuals::sidebar().action_stroke)
                .color(t.ink_tertiary())
                .group_hover_color(group.clone(), t.text)
                .into_any_element()
        } else {
            let dots_selector = format!("agent-sidebar-show-more-dots-{machine_key}");
            let dot = |group: SharedString| {
                div()
                    .size(px(visuals::sidebar().more_dot))
                    .rounded_full()
                    .bg(t.ink_tertiary())
                    .group_hover(group, |s| s.bg(t.text))
            };
            h_flex()
                .debug_selector(move || dots_selector.clone())
                .gap(px(visuals::spacing().mark))
                .items_center()
                .child(dot(group.clone()))
                .child(dot(group.clone()))
                .child(dot(group.clone()))
                .into_any_element()
        };
        div()
            .id(SharedString::from(format!(
                "agent-sidebar-show-more-{machine_key}"
            )))
            .debug_selector(move || selector.clone())
            .group(group)
            .w_full()
            .min_w_0()
            .h(px(SHOW_MORE_HEIGHT))
            .pl(px(text_inset))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .flex()
            .items_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover_bg))
            .tooltip(tooltip(label))
            .on_click(cx.listener(move |s, _, _, cx| {
                if !s.section_expanded.remove(&toggle_key) {
                    s.section_expanded.insert(toggle_key.clone());
                }
                s.mark_dirty(cx);
            }))
            .child(glyph)
            .into_any_element()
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
    pub(super) fn visible_cloud_entries(&self, _s: &Sessions, cx: &App) -> Vec<CloudEntry> {
        #[cfg(feature = "dev-capture")]
        if let Some((entries, _)) = &self.lab_cloud {
            return entries.clone();
        }
        let cloud_on = crate::features::flags::cloud_enabled(&self.preferences, cx);
        let signed_in = matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
        if !(cloud_on && signed_in) {
            return Vec::new();
        }
        self.catalog.read(cx).visible_projects(cx)
    }

    // ------------------------------------------------------------ layout sync

    /// Ensures the cached flat virtualized [`SidebarLayout`] and `ListState`
    /// are up to date. Skips all work while scrolling when nothing structural
    /// or animated changed.
    pub(super) fn ensure_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.list_mode(cx);
        let heading_height = if mode.source == Source::MachineSections {
            layout::section_heading_height()
        } else {
            theme::control()
        };
        let row_stride = self.card_stride(mode.two_line);
        if !self.layout_dirty
            && self.layout.mode == mode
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
        let animate = !cx.reduce_motion() && self.layout.mode == mode;
        if self.sidebar_computers(cx) {
            let s = self.sessions.read(cx);
            let entries = self.visible_cloud_entries(s, cx);
            let machines = self.resolve_machines(s, &entries, cx);
            let owner = (!searching).then(|| s.active_machine());
            let builder = LayoutBuilder::new(mode, row_stride, heading_height);
            let Some(mut next) = self.device_chats(builder, s, &machines, query, row_stride, cx) else {
                self.layout.rail_machines = machines;
                return;
            };
            next.rail_machines = machines;
            self.devices.reconcile(
                &mut self.list_state,
                &mut self.layout,
                &next,
                owner,
                animate && !self.search_open,
            );
            self.layout = next;
            return;
        }
        self.devices = Default::default();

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
            // Space state comes from the library. Local folders, Chats and
            // remote projects instead fold in the sidebar itself.
            if mode.group_heading.is_some() && !self.search_open {
                for (key, section) in &self.layout.sections {
                    if !matches!(section.key, recent::Group::Space(_)) {
                        self.motion.remember(key, !section.folded);
                        groups.push((key.clone(), !self.folded_groups.contains(&section.key)));
                    }
                }
            }
            (cloud_entries, active_hosted, groups)
        };
        let refs: Vec<(&str, bool)> = motion_groups
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect();
        if self
            .motion
            .sync(&refs, searching || self.search_open, animate)
        {
            window.request_animation_frame();
        }

        let next_layout = {
            let s = self.sessions.read(cx);
            let machines = if self.overview {
                self.overview_scope(s, &cloud_entries, cx)
            } else {
                self.resolve_machines(s, &cloud_entries, cx)
            };
            self.build_layout_for_mode(
                mode,
                s,
                &machines,
                active_hosted.as_deref(),
                query,
                row_stride,
                heading_height,
                cx,
            )
        };
        let anchor = (self.layout.mode != mode).then(|| self.list_state.logical_scroll_top());
        layout::sync_list_state(
            &self.list_state,
            &self.layout.row_keys,
            &next_layout.row_keys,
        );
        if let Some(mut top) = anchor
            && let Some((key, _)) = self.layout.row_keys.get(top.item_ix)
            && let Some(index) = next_layout.row_keys.iter().position(|(id, _)| id == key)
        {
            top.item_ix = index;
            top.offset_in_item = top.offset_in_item.min(px(next_layout.rows[index].height));
            self.list_state.scroll_to(top);
        }
        self.layout = next_layout;
    }

    pub(super) fn machine_has_matching_content(
        &self,
        s: &Sessions,
        machine: &Machine,
        query: Option<&str>,
    ) -> bool {
        let Some(q) = query else {
            return true;
        };
        if machine.is_remote() {
            return s.library().cards.iter().any(|card| {
                card.machine == *machine && s.listed(card) && Self::card_matches(s, card, q)
            });
        }
        for space in s.library().session_groups_of(machine) {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            if self
                .visible_rows(s, &place)
                .iter()
                .any(|c| Self::card_matches(s, c, q))
            {
                return true;
            }
        }
        let loose = Place::loose(machine.clone());
        self.visible_rows(s, &loose)
            .iter()
            .any(|c| Self::card_matches(s, c, q))
    }

    fn measure_machine_body_height(
        &self,
        s: &Sessions,
        machine: &Machine,
        row_stride: f32,
    ) -> (f32, usize) {
        let mut h = 0.;
        let mut card_count = 0usize;
        let spaces: Vec<SessionGroup> = s.library().session_groups_of(machine).cloned().collect();
        for space in &spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = self.visible_rows(s, &place);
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
        let cards = self.visible_rows(s, &loose);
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
    pub(super) fn append_tree_machine_body(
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
        let spaces: Vec<SessionGroup> = s.library().session_groups_of(machine).cloned().collect();
        let mut shown_spaces = false;

        for space in &spaces {
            let place = Place {
                machine: space.machine.clone(),
                space: Some(space.id.clone()),
            };
            let all = self.visible_rows(s, &place);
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
                    indent: BODY_INSET,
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
                            indent: BODY_INSET + SPACE_BODY_INSET,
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
                            style: CardRowStyle::Standard,
                            indent: BODY_INSET + SPACE_BODY_INSET,
                            subtitle: None,
                        },
                    );
                }
                let space_child_end = builder.row_len();
                builder.mark_space_guides(space_child_start, space_child_end, &space.id);
            }
        }

        let loose = Place::loose(machine.clone());
        let cards: Vec<Card> = self
            .visible_rows(s, &loose)
            .into_iter()
            .filter(|c| query.is_none_or(|q| Self::card_matches(s, c, q)))
            .collect();
        let chats_heading = match query {
            Some(_) => shown_spaces && !cards.is_empty(),
            None => !machine.is_remote() || !spaces.is_empty(),
        };
        if chats_heading {
            builder.push_row(
                format!("chats-heading:{chats_key}"),
                SUBHEADING_HEIGHT,
                SidebarRowKind::ChatsHeading {
                    machine: machine.clone(),
                    key: chats_key.to_owned(),
                    indent: BODY_INSET,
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
                    style: CardRowStyle::Standard,
                    indent: BODY_INSET,
                    subtitle: None,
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
                    indent: BODY_INSET,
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
        // Keep the art visible between sessions. Only suppress the decorative
        // empty label on a single computer, never the search results or actions.
        let illustrated = self.has_custom_surface();
        if illustrated
            && (matches!(row.kind, SidebarRowKind::BottomPad)
                || (!self.search_open
                    && self.layout.mode.source == Source::SelectedMachine
                    && matches!(row.kind, SidebarRowKind::EmptyMachine { .. })))
        {
            return div().w_full().h(px(row.height)).into_any_element();
        }
        let content = self.render_row_kind(s, row, t, cx);
        let slide_y = self.drag.slides.offset(&row.key);
        let machine_guide_x = metric::SIDEBAR_ROW_LEFT_GAP + MACHINE_GUIDE_X;
        let space_guide_x = metric::SIDEBAR_ROW_LEFT_GAP + BODY_INSET + SPACE_GUIDE_X;
        div()
            .relative()
            .w_full()
            .min_w_0()
            .h(px(row.height))
            .when(row.clipped, |d| d.overflow_hidden())
            .when(self.framed_controls(), |d| d.bg(self.paper(t)))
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
                    .when(row.clipped, |d| d.flex_shrink_0())
                    .when(slide_y.abs() >= 0.25, |d| d.top(px(slide_y)))
                    .child(content),
            )
            .into_any_element()
    }

    pub(super) fn render_row_kind(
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
        let heading_frame = || match self.layout.mode.group_heading {
            Some(h) => div()
                .w_full()
                .min_w_0()
                .px(px(h.inset))
                .pt(px(h.margin_top)),
            None => h_pad(div()),
        };
        if let Some(section) = self.layout.sections.get(&row.key)
            && !matches!((&self.renaming, &section.key), (Some((Naming::Space(id), _)), super::recent::Group::Space(key)) if id == key)
        {
            return heading_frame()
                .child(self.recent_heading(section, s, t, cx))
                .into_any_element();
        }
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
            SidebarRowKind::SectionMachineHeading {
                machine_idx,
                top_pad,
                first_cloud_section,
                show_divider,
                connecting,
            } => {
                let Some(meta) = self.layout.machines.get(*machine_idx) else {
                    return div().into_any_element();
                };
                let divider_key = match meta {
                    MachineMeta::Local { .. } => "local".to_owned(),
                    MachineMeta::Cloud { entry, .. } => entry.id.clone(),
                    MachineMeta::Remote { device_id, .. } => device_id.clone(),
                    MachineMeta::Creating { key, .. } => key.clone(),
                };
                if *show_divider {
                    let above = ((*top_pad - 1.) / 2.).max(0.).floor();
                    let below = (*top_pad - 1. - above).max(0.);
                    let divider_sel = format!("agent-sidebar-section-divider-{divider_key}");
                    h_pad(div())
                        .when(*first_cloud_section, |d| {
                            d.debug_selector(|| "agent-sidebar-cloud-projects".into())
                        })
                        .child(
                            div()
                                .w_full()
                                .pt(px(above))
                                .pb(px(below))
                                .px(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                                .child(
                                    div()
                                        .debug_selector(move || divider_sel.clone())
                                        .w_full()
                                        .h(px(1.))
                                        .bg(t.sidebar_divider),
                                ),
                        )
                        .child(self.render_section_machine_heading(
                            s,
                            meta,
                            *connecting,
                            false,
                            t,
                            cx,
                        ))
                        .into_any_element()
                } else {
                    h_pad(div())
                        .pt(px(*top_pad))
                        .when(*first_cloud_section, |d| {
                            d.debug_selector(|| "agent-sidebar-cloud-projects".into())
                        })
                        .child(self.render_section_machine_heading(
                            s,
                            meta,
                            *connecting,
                            false,
                            t,
                            cx,
                        ))
                        .into_any_element()
                }
            }
            SidebarRowKind::CloudStatusBanner { failed, top_pad } => {
                let cloud_mark = Icon::product(ProductIcon::Cloud)
                    .with_size(px(HEADING_GLYPH))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(t.ink_tertiary())
                    .into_any_element();
                let heading = if *failed {
                    Self::machine_heading(
                        "cloud-retry",
                        Some(cloud_mark),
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
                        Some(cloud_mark),
                        tr("cloud.home.loading").into(),
                        theme::sidebar_machine_ink(t.dark),
                        None,
                        None,
                        |_, _, _| {},
                        vec![
                            Spinner::new(
                                "agent-sidebar-cloud-loading-spinner",
                                theme::alpha(t.muted, visuals::tints().spinner_track),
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
                indent,
            } => {
                heading_frame()
                    .child(div().w_full().min_w_0().pl(px(*indent)).child(
                        self.space_heading_element(
                            space_id, name, machine, *folded, *summary, *frame, false, t, cx,
                        ),
                    ))
                    .into_any_element()
            }
            SidebarRowKind::DeviceDraft => self.device_draft_row(row.height, row.closing, t, cx),
            SidebarRowKind::DeviceEmpty { connecting } => h_flex()
                .when(!row.closing, |d| d.debug_selector(|| "agent-sidebar-device-empty".into()))
                .h(px(row.height))
                .pl(px(self.machine_name_left()))
                .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                .items_center()
                .text_size(px(theme::ty().left.meta))
                .text_color(t.ink_tertiary())
                .child(div().min_w_0().truncate().child(tr(if *connecting {
                    "ade.newMachine.step.connecting"
                } else {
                    "puppytwo.sidebar.noChatsYet"
                })))
                .into_any_element(),
            SidebarRowKind::DeviceSearchGroup(name) => h_flex()
                .pl(px(self.machine_mark_left()))
                .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                .h(px(row.height))
                .items_center()
                .text_size(px(theme::ty().left.meta))
                .text_color(t.ink_tertiary())
                .child(div().min_w_0().truncate().child(name.clone()))
                .into_any_element(),
            SidebarRowKind::DirectoryIssue(message) => div()
                .debug_selector(|| "agent-sidebar-directory-issue".into())
                .w_full()
                .h(px(row.height))
                .px(px(visuals::spacing().panel))
                .flex()
                .items_center()
                .text_size(px(theme::ty().left.meta))
                .text_color(t.muted)
                .child(div().min_w_0().line_clamp(3).child(message.clone()))
                .into_any_element(),
            SidebarRowKind::MachineStatus(status) => div()
                .debug_selector(|| "agent-sidebar-offline".into())
                .w_full()
                .h(px(34.))
                .px(px(visuals::spacing().panel))
                .flex()
                .items_center()
                .text_size(px((theme::ty().left.content - 1.).max(11.)))
                .text_color(t.muted)
                .child(div().min_w_0().truncate().child(status.clone()))
                .into_any_element(),
            SidebarRowKind::PathHeading(path) => heading_frame()
                .child(self.path_heading(path, s, t, cx))
                .into_any_element(),
            SidebarRowKind::ChatsHeading {
                machine,
                key,
                indent,
            } => h_pad(div())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(*indent))
                        .child(self.render_heading(
                            key,
                            tr("puppytwo.sidebar.chats").into(),
                            Place::loose(machine.clone()),
                            None,
                            Vec::new(),
                            false,
                            t,
                            cx,
                        )),
                )
                .into_any_element(),
            SidebarRowKind::Card {
                card_id,
                place: _,
                display_index,
                style,
                indent,
                subtitle,
            } => {
                let Some(card) = s.library().card(card_id) else {
                    return div().into_any_element();
                };
                // Indent content inside the selection, keeping every highlight aligned.
                let inset = (self.view.groups_by_path()
                    && matches!(style, CardRowStyle::Standard)
                    && self.card_template().is_none())
                .then_some(*indent);
                let frame = if inset.is_some() {
                    div().w_full().min_w_0().px(px(visuals::spacing().normal))
                } else {
                    h_pad(div()).pl(px(metric::SIDEBAR_ROW_LEFT_GAP + *indent))
                };
                frame
                    .child(self.render_card_row(
                        s,
                        card,
                        inset,
                        *display_index,
                        *style,
                        subtitle.as_ref(),
                        row.closing,
                        t,
                        cx,
                    ))
                    .into_any_element()
            }
            SidebarRowKind::ShowMore {
                machine_key,
                expanded,
                hidden_count,
                indent,
            } => {
                h_pad(div())
                    .child(div().w_full().min_w_0().pl(px(*indent)).child(
                        self.render_show_more_row(machine_key, *expanded, *hidden_count, t, cx),
                    ))
                    .into_any_element()
            }
            SidebarRowKind::EmptySpace {
                place,
                space_id,
                indent,
            } => h_pad(div())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(*indent))
                        .child(self.empty_space_element(place, space_id, row.closing, t, cx)),
                )
                .into_any_element(),
            SidebarRowKind::EmptyMachine {
                machine,
                key,
                indent,
            } => h_pad(div())
                .when(self.view.groups_by_path(), |d| {
                    d.pl(px(
                        self.machine_name_left() - metric::SIDEBAR_ROW_CONTENT_LEFT
                    ))
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(*indent))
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
                        .text_color(t.ink_tertiary())
                        .child(tr("puppytwo.sidebar.noMatches")),
                )
                .into_any_element(),
            SidebarRowKind::TopPad | SidebarRowKind::BottomPad => {
                div().w_full().h(px(row.height)).into_any_element()
            }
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
        let heading = match self.layout.mode.source {
            Source::MachineSections => {
                let connecting = match meta {
                    MachineMeta::Local { .. }
                    | MachineMeta::Remote { .. }
                    | MachineMeta::Creating { .. } => false,
                    MachineMeta::Cloud { entry, .. } => self.is_cloud_connecting(s, &entry.id, cx),
                };
                self.render_section_machine_heading(s, meta, connecting, true, t, cx)
            }
            _ => self.render_machine_heading_from_meta(s, meta, true, t, cx),
        };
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
            windows: false,
            capabilities_known: false,
            can_rename: false,
            can_delete: false,
            can_manage_members: false,
            appearance: None,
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
    pub(in crate::app) fn lab_cloud_kyoto(&mut self, cx: &mut Context<Self>) {
        let entries = vec![CloudEntry {
            id: "lab-kyoto-trip".into(),
            name: "京都五日游".into(),
            org: None,
            updated: None,
            windows: false,
            capabilities_known: false,
            can_rename: false,
            can_delete: false,
            can_manage_members: false,
            appearance: None,
        }];
        self.lab_cloud = Some((entries, "lab-kyoto-trip".into()));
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
