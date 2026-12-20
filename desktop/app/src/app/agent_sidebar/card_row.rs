//! Unified card row rendering for [`AgentSidebar`].
//!
//! All presentation styles share the exact same interaction contract
//! (selection, click-to-show, right-click context menu, drag-and-drop,
//! spring-load feedback, inline rename, teammate owner avatar, private-task
//! lock icon, and hover `...` menu button). Every row follows the sidebar's
//! design language (`ade-sidebar-redesign/language.html`): one piece of
//! information in one place, drawn one way, and every row names its provider
//! — providers are equals, no computer has a default one.
//! - [`CardRowStyle::Standard`] (every single-line layout): the provider's
//!   one-colour logo (or a multi-session card's split mark) leads, the status
//!   mark sits at the end.
//! - [`CardRowStyle::TwoLine`]: status lane + title on line 1; time, the
//!   provider logo(s) and the status words that need the person on line 2.
use super::layout::{CardRowStyle, two_line_row_height};
use super::model::{CardPresentation, format_compact_time};
use super::*;
use crate::theme::visuals;
use crate::ui::loading::{self, model::Shape};

fn skeleton(id: &'static str, width: f32, height: f32) -> AnyElement {
    let shape = Shape {
        x: 0.,
        y: 0.,
        width: width.into(),
        height: height.into(),
        radius: 4.,
    };
    loading::placeholder(id, width, height, vec![shape]).into_any_element()
}

impl CardPresentation {
    // Replace only the unknown fields, keeping row height, actions and status intact.
    fn title_element(&self, index: usize) -> Div {
        let title = div().flex_1().min_w_0();
        if !self.loading {
            return title.truncate().child(self.title.clone());
        }
        const WIDTHS: [f32; 5] = [128., 92., 148., 110., 80.];
        let width = WIDTHS[index % WIDTHS.len()];
        title
            .flex()
            .items_center()
            .h(px(theme::ty().left.line_height))
            .overflow_hidden()
            .child(skeleton("remote-chat-title", width, 10.))
    }

    fn provider_glyph(&self, key: Option<&str>, edge: f32, t: &Theme) -> AnyElement {
        if self.remote && key.is_none() {
            div().size(px(edge)).flex_shrink_0().into_any_element()
        } else {
            card_mark::inline_agent_glyph(key, edge, t).into_any_element()
        }
    }
}

impl AgentSidebar {
    pub(super) fn card_template(&self) -> Option<&po_ui_templates::surface::Node> {
        use po_ui_templates::surface::{Region, Slot};
        let root = self.card_skin.root(Region::ChatCard);
        root.find(Slot::CardBody).is_none().then_some(root)
    }

    pub(super) fn card_stride(&self, two_line: bool) -> f32 {
        if let Some(node) = self.card_template() {
            return node
                .paint
                .height_px()
                .map(f32::from)
                .unwrap_or_else(two_line_row_height)
                .max(28.);
        }
        if two_line {
            two_line_row_height()
        } else {
            theme::sidebar_stride()
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_card_row(
        &self,
        s: &Sessions,
        card: &Card,
        inset: Option<f32>,
        index: usize,
        style: CardRowStyle,
        subtitle: Option<&SharedString>,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let info = self.card_presentation(s, card, cx);
        let id = card.id.clone();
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
        let row_group = SharedString::from(format!("sidebar-row-{row_id}"));

        // Custom cards share the ID, rename field and complete click/drag/menu
        // path of the native two-line row, including drag ghosts.
        let style = if self.card_template().is_some() || self.card_skin.regions.chat_card.is_some()
        {
            CardRowStyle::TwoLine
        } else {
            style
        };
        let element = match style {
            CardRowStyle::Standard => self.render_standard_card_row(
                s, card, &info, inset, index, row_id, row_group, menu_open, renaming, ghost, t, cx,
            ),
            CardRowStyle::TwoLine => self.render_two_line_card_row(
                card, &info, index, row_id, row_group, menu_open, renaming, subtitle, ghost, t, cx,
            ),
        };

        if !ghost && self.drag.hides_card(&id) {
            return div()
                .w_full()
                .min_w_0()
                .invisible()
                .child(element)
                .into_any_element();
        }
        element
    }

    #[allow(clippy::too_many_arguments)]
    fn render_standard_card_row(
        &self,
        s: &Sessions,
        card: &Card,
        info: &CardPresentation,
        inset: Option<f32>,
        index: usize,
        row_id: SharedString,
        row_group: SharedString,
        menu_open: bool,
        renaming: Option<Entity<TextInput>>,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = card.id.clone();
        let card_mark_style = self
            .preferences
            .read(cx)
            .state
            .experimental
            .left_sidebar_card_mark;
        let leading_mark =
            if info.remote && info.agent_icon_key.is_none() && card.sessions.len() == 1 {
                info.provider_glyph(None, ROW_MARK, t)
            } else {
                card_mark::render_card_mark(
                    s,
                    card,
                    card_mark_style,
                    info.shown,
                    row_group,
                    ghost,
                    t,
                    cx,
                )
            };
        let align_to_machine = self.layout.mode.aligns_with_machine();
        let leading_selector = format!("agent-sidebar-card-mark-{id}");
        use po_ui_templates::surface::Region;
        let card_style = self.card_skin.root(Region::ChatCard);
        let colors =
            self.card_skin
                .resolve_chat_card(t, info.shown || menu_open, info.draft, info.unread);
        let mut row = SidebarRow::new(row_id)
            .variant(RowVariant::Nav)
            .text_size(px(theme::conversation_size()))
            .when(align_to_machine, |r| r.indent(SECTION_ICON_ALIGN_INSET))
            .when_some(inset, |r, indent| {
                r.h(px(theme::sidebar_stride()))
                    .my_0()
                    .pl(px(visuals::sidebar().row_inset + indent))
                    .pr(px(visuals::sidebar().trailing_inset))
            })
            .selected(info.shown)
            .open(menu_open)
            .leading(
                div()
                    .when(inset.is_none(), |d| d.mr(px(visuals::sidebar().mark_gap)))
                    .when(!ghost, |d| {
                        d.debug_selector(move || leading_selector.clone())
                    })
                    .child(leading_mark),
            )
            .text_color(colors.title)
            .when_some(colors.selected_title, |r, c| r.hover_ink(c))
            .when(info.unread, |r| {
                r.font_weight(FontWeight(visuals::sidebar().unread_weight))
            });

        if !ghost {
            let selector = format!("agent-sidebar-row-{index}");
            let drag = CardDrag {
                card: id.clone(),
                title: info.title.clone(),
                icon: info.agent_icon_key.clone(),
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

        row = match renaming {
            Some(input) => row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(input),
            ),
            None if info.is_locked_own => {
                let lock_selector = format!("agent-sidebar-lock-{id}");
                row.child(Self::locked_title_element(
                    info.title.clone(),
                    lock_selector,
                    ghost,
                    t,
                ))
            }
            None if info.loading => row.child(info.title_element(index)),
            None => row.label(info.title.clone()),
        };

        if let Some(chat_badge) = Self::chat_origin_element(&id, info, ghost, t) {
            row = row.child(chat_badge);
        }
        if let Some(owner_el) = Self::teammate_owner_element(&id, info, ghost) {
            row = row.child(owner_el);
        }
        if let Some(badge) = &info.remote_badge {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .px(px(visuals::spacing().compact))
                    .py(px(visuals::spacing().stroke))
                    .rounded(px(visuals::corners().chip))
                    .bg(theme::alpha(t.muted, visuals::tints().remote_badge))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.ink_tertiary())
                    .child(badge.clone()),
            );
        }
        if let Some(mark) = info.mark {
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
                    .child(Self::status_mark(mark, &status_id, STATUS_MARK)),
            );
        }
        if !info.draft && !ghost {
            row = row.action(self.card_more_action(&id, menu_open, cx));
        }
        let paint = if info.shown || menu_open {
            card_style.paint.without_background()
        } else {
            card_style.paint.clone()
        };
        row = paint
            .apply(row, false)
            .gap(px(card_style.gap_px().into()))
            .when_some(colors.hover, |r, color| r.hover_tint(color))
            .when_some(colors.selected_bg, |r, color| r.bg(color));
        if !ghost && let Some(spring) = self.drag.spring_visual_for(&id) {
            if let Some(fill_color) = Self::spring_fill_color(spring, t) {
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
        row.into_any_element()
    }

    /// Clean two-line interactive card row for `LeftSidebarLayout::TwoLine`
    /// (and `ComputerRail` two-line mode), reusing exact existing Agent marks,
    /// hover/selected fills, and context menus.
    #[allow(clippy::too_many_arguments)]
    fn render_two_line_card_row(
        &self,
        card: &Card,
        info: &CardPresentation,
        index: usize,
        row_id: SharedString,
        row_group: SharedString,
        menu_open: bool,
        renaming: Option<Entity<TextInput>>,
        subtitle: Option<&SharedString>,
        ghost: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = card.id.clone();
        let lit = info.shown || menu_open;
        let rest_bg = theme::sidebar_nav_row_bg(lit, false, t);
        let hover_bg = theme::sidebar_nav_row_bg(lit, true, t);
        let colors = self
            .card_skin
            .resolve_chat_card(t, lit, info.draft, info.unread);
        let title_color = colors.title;

        let in_rail = self.layout.mode.rail;
        let compact_two_line = self.hide_computer_logo(cx) || in_rail;
        let leading = Self::two_line_leading_dot(&id, info.mark, compact_two_line, ghost);

        let title_el: AnyElement = match renaming {
            Some(input) => div()
                .flex_1()
                .min_w_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(input)
                .into_any_element(),
            None if info.is_locked_own => {
                let lock_selector = format!("agent-sidebar-lock-{id}");
                Self::locked_title_element(info.title.clone(), lock_selector, ghost, t)
                    .into_any_element()
            }
            None => info.title_element(index).into_any_element(),
        };

        let mut row = if let Some(render) = self.card_skin.regions.chat_card {
            let height = self.card_stride(self.layout.mode.two_line) - 2.;
            let title = h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .child(title_el)
                .children(Self::chat_origin_element(&id, info, ghost, t))
                .children(Self::teammate_owner_element(&id, info, ghost));
            let mut ui = po_ui_templates::native::ChatCardUi {
                inks: crate::features::ui_templates::inks(t),
                selected: info.shown,
                draft: info.draft,
                unread: info.unread,
                ghost,
                height,
                running: matches!(info.mark, Some(Mark::Running)),
                waiting: matches!(info.mark, Some(Mark::Waiting)),
                title: Some(title.into_any_element()),
                mark: Some(info.provider_glyph(info.agent_icon_key.as_deref(), ROW_MARK, t)),
                status: info.mark.map(|m| {
                    Self::styled_status_mark(m, &format!("{id}-{ghost}"), STATUS_MARK, None)
                }),
                more: (!info.draft && !ghost)
                    .then(|| self.card_more_action(&id, menu_open, cx).into_any_element()),
                updated: format_compact_time(info.updated_at_ms),
            };
            let custom = render(&mut ui);
            h_flex()
                .id(row_id)
                .group(row_group.clone())
                .relative()
                .items_center()
                .w_full()
                .h(px(height))
                .overflow_hidden()
                .text_color(title_color)
                .bg(colors.selected_bg.unwrap_or(rest_bg))
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(colors.hover.unwrap_or(hover_bg)))
                .child(custom)
                .children(ui.title)
        } else if let Some(root) = self.card_template() {
            use crate::features::ui_templates as parts;
            use po_ui_templates::surface::Slot;
            let selected_ink = colors.selected_title;
            let mut title = Some(title_el);
            let children = parts::children(root, |node| {
                let edge = node.paint.width_px().map(f32::from).unwrap_or(16.);
                let el = match node.slot {
                    Slot::AgentIcon => parts::decorate(
                        node,
                        info.provider_glyph(info.agent_icon_key.as_deref(), edge, t),
                    ),
                    Slot::CardTitle => {
                        let main = h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(visuals::spacing().tight))
                            .children(title.take())
                            .children(Self::chat_origin_element(&id, info, ghost, t))
                            .children(Self::teammate_owner_element(&id, info, ghost));
                        node.paint
                            .apply(main, true)
                            .when_some(selected_ink, |title, ink| title.text_color(ink))
                            .into_any_element()
                    }
                    Slot::Subtitle => {
                        parts::label(node, info.remote_badge.as_ref().or(subtitle)?.clone())
                    }
                    Slot::Timestamp => parts::label(node, format_compact_time(info.updated_at_ms)?),
                    Slot::Running | Slot::Unread => {
                        let mark = if node.slot == Slot::Unread {
                            if !info.unread {
                                return None;
                            }
                            Mark::Unread
                        } else {
                            let mark = info.mark?;
                            if matches!(mark, Mark::Unread) {
                                return None;
                            }
                            mark
                        };
                        let key = format!("{}-{ghost}-{:?}", id, node.slot);
                        parts::decorate(
                            node,
                            Self::styled_status_mark(mark, &key, edge, node.paint.ink().map(rgba)),
                        )
                    }
                    Slot::More if !info.draft && !ghost => {
                        let selector = format!("agent-template-more-{id}");
                        parts::decorate(
                            node,
                            div()
                                .debug_selector(move || selector)
                                .child(self.card_more_action(&id, menu_open, cx))
                                .into_any_element(),
                        )
                    }
                    _ => return None,
                };
                Some(el)
            });
            let text_color = colors.selected_title.unwrap_or(t.text);
            let transparent = root.paint.background.is_some_and(|c| c & 255 == 0);
            let rest_bg = if transparent {
                theme::alpha(
                    t.accent,
                    if lit {
                        visuals::tints().card_selected
                    } else {
                        0.
                    },
                )
            } else {
                rest_bg
            };
            let hover_bg = if transparent {
                let tints = visuals::tints();
                theme::alpha(
                    t.accent,
                    if lit {
                        tints.card_selected_hover
                    } else {
                        tints.card_hover
                    },
                )
            } else {
                hover_bg
            };
            let selected = colors.selected_bg;
            let rest_bg = selected.unwrap_or(rest_bg);
            let hover_bg = colors.hover.or(selected).unwrap_or(hover_bg);
            parts::group(root)
                .id(row_id)
                .group(row_group.clone())
                .relative()
                .w_full()
                .h(px(self.card_stride(true) - 2.))
                .overflow_hidden()
                .when(root.paint.background.is_none() || lit, |d| d.bg(rest_bg))
                .text_color(title_color)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(text_color))
                .children(children)
        } else {
            let meta_line = Self::two_line_meta_line(&id, info, subtitle, ghost, t);

            let has_more = !info.draft && !ghost;
            let two_line_pl = if in_rail {
                metric::SIDEBAR_ROW_CONTENT_LEFT
            } else if compact_two_line {
                metric::SIDEBAR_ROW_CONTENT_LEFT + SECTION_ICON_ALIGN_INSET
            } else {
                metric::SIDEBAR_ROW_CONTENT_LEFT + AVATAR_INSET
            };
            let two_line_gap = if compact_two_line {
                TWO_LINE_COMPACT_GAP
            } else {
                AVATAR_GAP
            };
            let row_h = two_line_row_height() - 2.;
            let card_style = self
                .card_skin
                .root(po_ui_templates::surface::Region::ChatCard);
            let rest_bg = colors
                .selected_bg
                .or_else(|| {
                    card_style
                        .paint
                        .background
                        .filter(|_| !lit)
                        .map(theme::template_color)
                })
                .unwrap_or(rest_bg);
            let hover_bg = colors.hover.unwrap_or(hover_bg);
            let row = h_flex()
                .id(row_id)
                .group(row_group.clone())
                .relative()
                .w_full()
                .min_w_0()
                .h(px(row_h))
                .pl(px(two_line_pl))
                .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
                .py(px(visuals::spacing().inline))
                .gap(px(card_style.gap.map_or(two_line_gap, f32::from)))
                .items_start();
            card_style
                .paint
                .without_background()
                .apply(row, false)
                .bg(rest_bg)
                .text_color(title_color)
                .cursor(theme::clickable_cursor())
                .hover({
                    let hover_fg = colors.selected_title.unwrap_or(t.text);
                    move |s| s.bg(hover_bg).text_color(hover_fg)
                })
                .child(leading)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(visuals::sidebar().two_line_gap))
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(px(visuals::spacing().compact))
                                .text_size(px(theme::conversation_size()))
                                .line_height(px(theme::ty().left.line_height))
                                .when(info.unread, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .child(title_el)
                                .children(Self::chat_origin_element(&id, info, ghost, t))
                                .children(Self::teammate_owner_element(&id, info, ghost)),
                        )
                        .child(meta_line),
                )
                .when(has_more, |d| {
                    let more = self.card_more_action(&id, menu_open, cx);
                    d.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(metric::TREE_ROW_ACTION_INSET))
                            .when(!menu_open, |d| {
                                d.invisible()
                                    .group_hover(row_group.clone(), |s| s.visible())
                            })
                            .child(more),
                    )
                })
        };

        if !ghost {
            let selector = format!("agent-sidebar-row-{index}");
            let style_selector = format!("agent-sidebar-two-line-row-{id}");
            let drag = CardDrag {
                card: id.clone(),
                title: info.title.clone(),
                icon: info.agent_icon_key.clone(),
                grab: Point::default(),
            };
            let (click, right_id) = (id.clone(), id.clone());
            row = row
                .debug_selector(move || selector.clone())
                .child(
                    div()
                        .debug_selector(move || style_selector.clone())
                        .absolute()
                        .size_0(),
                )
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
            if let Some(spring) = self.drag.spring_visual_for(&id) {
                if let Some(fill_color) = Self::spring_fill_color(spring, t) {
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
        }
        div()
            .w_full()
            .min_w_0()
            .py(px(visuals::spacing().stroke))
            .child(row)
            .into_any_element()
    }

    /// Line 1's leading lane: the row's status mark, the same one every
    /// sidebar row uses, or nothing when the card needs no attention.
    fn two_line_leading_dot(
        card_id: &str,
        mark: Option<Mark>,
        compact: bool,
        ghost: bool,
    ) -> AnyElement {
        let slot_w = if compact {
            TWO_LINE_COMPACT_DOT_SLOT
        } else {
            AVATAR
        };
        let mark_size = if compact {
            TWO_LINE_COMPACT_DOT_SLOT
        } else {
            STATUS_MARK
        };
        let dot_selector = format!("agent-sidebar-two-line-dot-{card_id}");
        let mark_selector = match mark {
            Some(Mark::Unread) => format!("agent-sidebar-two-line-unread-{card_id}"),
            _ => format!("agent-sidebar-two-line-active-dot-{card_id}"),
        };
        let status_id = if ghost {
            format!("ghost-{card_id}")
        } else {
            card_id.to_owned()
        };
        div()
            .w(px(slot_w))
            .h(px(theme::ty().left.line_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .when(!ghost, |d| d.debug_selector(move || dot_selector.clone()))
            .when_some(mark, |d, mark| {
                d.child(
                    div()
                        .when(!ghost, |m| m.debug_selector(move || mark_selector.clone()))
                        .child(Self::status_mark(mark, &status_id, mark_size)),
                )
            })
            .into_any_element()
    }

    fn two_line_meta_line(
        card_id: &str,
        info: &CardPresentation,
        subtitle: Option<&SharedString>,
        ghost: bool,
        t: &Theme,
    ) -> AnyElement {
        let sep = |t: &Theme| div().flex_shrink_0().text_color(t.ink_faint()).child("·");

        let mut line = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(visuals::spacing().compact))
            .overflow_hidden()
            .text_size(px((theme::ty().left.meta - 0.5).max(10.5)))
            .line_height(px(theme::ty().left.meta + 4.))
            .text_color(t.ink_tertiary());

        // 1. Relative time / date leading line 2.
        let mut has_prev = false;
        if let Some(time_text) = format_compact_time(info.updated_at_ms) {
            let time_sel = format!("agent-sidebar-two-line-time-{card_id}");
            line = line.child(
                div()
                    .flex_shrink_0()
                    .when(!ghost, |d| d.debug_selector(move || time_sel.clone()))
                    .child(time_text),
            );
            has_prev = true;
        }

        // 2. Icon-only provider logo(s) right after the time, on every row.
        if !info.agent_icon_keys.is_empty() {
            let logo_selector = format!("agent-sidebar-two-line-provider-logo-{card_id}");
            let mut logos = h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(visuals::spacing().mark))
                .when(!ghost, |d| d.debug_selector(move || logo_selector.clone()));
            for key in &info.agent_icon_keys {
                logos = logos.child(info.provider_glyph(key.as_deref(), 12., t));
            }
            line = line.child(logos);
            has_prev = true;
        }

        // 3. Optional active status words; only the two that need the person
        // carry colour (Needs approval amber, Failed red).
        let status_label = match info.mark {
            Some(Mark::Running) => Some((tr("puppytwo.sidebar.statusRunning"), t.ink_tertiary())),
            Some(Mark::Waiting) => Some((
                tr("puppytwo.sidebar.statusWaiting"),
                theme::sidebar_status_waiting(t.dark),
            )),
            Some(Mark::Failed) => Some((
                tr("puppytwo.sidebar.statusFailed"),
                theme::sidebar_status_failed(t.dark),
            )),
            Some(Mark::Unread) | None => None,
        };
        if let Some((text, color)) = status_label {
            if has_prev {
                line = line.child(sep(t));
            }
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_color(color)
                    .font_weight(FontWeight::MEDIUM)
                    .child(text),
            );
            has_prev = true;
        }

        // 4. Optional shared team / space indicator.
        if info.is_shared_team {
            if has_prev {
                line = line.child(sep(t));
            }
            line = line.child(
                Icon::new("users")
                    .with_size(px(visuals::sidebar().detail_icon))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(t.ink_tertiary()),
            );
        } else if let Some(badge) = &info.remote_badge {
            if has_prev {
                line = line.child(sep(t));
            }
            line = line.child(div().min_w_0().truncate().child(badge.clone()));
        } else if let Some(sub) = subtitle {
            if has_prev {
                line = line.child(sep(t));
            }
            line = line.child(div().min_w_0().truncate().child(sub.clone()));
        }

        line.into_any_element()
    }

    fn locked_title_element(
        title: SharedString,
        lock_selector: String,
        ghost: bool,
        t: &Theme,
    ) -> Div {
        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(visuals::spacing().tight))
            .child(div().min_w_0().truncate().child(title))
            .child(
                div()
                    .when(!ghost, |d| d.debug_selector(move || lock_selector.clone()))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        Icon::new("lock-keyhole")
                            .with_size(px(visuals::sidebar().detail_icon))
                            .stroke(visuals::sidebar().action_stroke)
                            .color(t.ink_tertiary()),
                    ),
            )
    }

    fn chat_origin_element(
        id: &str,
        info: &CardPresentation,
        ghost: bool,
        t: &Theme,
    ) -> Option<AnyElement> {
        let (platform, chat_name) = info.chat_origin.as_ref()?;
        let (logo, fills) = crate::features::cloud::chat_platform_logo(*platform);
        let app = crate::features::cloud::chat_platform_name(*platform);
        let tip = tf(
            "native.chatApps.cardFromApp",
            &[
                ("app", Arg::Text(app)),
                ("chat", Arg::Text(chat_name.clone())),
            ],
        );
        let badge_sel = format!("agent-sidebar-chat-origin-{id}");
        let plat_sel = format!("agent-sidebar-chat-platform-{id}:{}", platform.wire());
        let badge_id = if ghost {
            SharedString::from(format!("agent-sidebar-ghost-chat-origin-{id}"))
        } else {
            SharedString::from(format!("agent-sidebar-chat-origin-{id}"))
        };
        let size = 15.;
        let scale = if fills { 1. } else { 0.66 };
        Some(
            div()
                .id(badge_id)
                .when(!ghost, |d| {
                    d.debug_selector(move || badge_sel.clone())
                        .tooltip(tooltip(tip))
                })
                .size(px(size))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .when(!fills, |d| {
                    d.bg(t.panel_raised)
                        .border_1()
                        .border_color(theme::alpha(t.text, visuals::tints().card_border))
                })
                .child(
                    div()
                        .when(!ghost, |d| d.debug_selector(move || plat_sel.clone()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(logo).size(px(size * scale)).flex_none()),
                )
                .into_any_element(),
        )
    }

    fn teammate_owner_element(
        id: &str,
        info: &CardPresentation,
        ghost: bool,
    ) -> Option<AnyElement> {
        if !info.is_teammate {
            return None;
        }
        let owner_name = info.owner_name.as_ref()?;
        let tone_key = info.owner_tone_key.as_deref().unwrap_or(owner_name);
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
        Some(
            div()
                .id(owner_el_id)
                .when(!ghost, |d| {
                    d.debug_selector(move || owner_selector.clone())
                        .tooltip(tooltip(tip))
                })
                .flex_shrink_0()
                .child(
                    PersonMark::new(mark_tone(tone_key) as usize, mark_initial(owner_name))
                        .side(16.),
                )
                .into_any_element(),
        )
    }

    fn card_more_action(&self, id: &str, menu_open: bool, cx: &Context<Self>) -> RowActionButton {
        let menu_id = id.to_owned();
        RowActionButton::more(SharedString::from(format!("agent-sidebar-more-{id}")))
            .label(tr("puppytwo.sidebar.more"))
            .no_tooltip()
            .open(menu_open)
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                s.open_menu(MenuTarget::Card(menu_id.clone()), e.position(), cx);
            }))
    }

    fn spring_fill_color(spring: drag::SpringVisual, t: &Theme) -> Option<Rgba> {
        match spring {
            drag::SpringVisual::Hover => Some(t.hover),
            drag::SpringVisual::PulseOn => Some(theme::alpha(t.text, visuals::tints().drop_pulse)),
            drag::SpringVisual::PulseOff | drag::SpringVisual::Fired => None,
        }
    }
}
