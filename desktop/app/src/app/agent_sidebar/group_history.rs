//! Optional search within a group, independent of its disclosure state.
use super::recent::Group;
use super::*;
use gpui_kit::base::input::{Escape, MoveDown, MoveUp};

enum HistoryAction {
    Previous,
    Next,
    Dismiss,
}

pub(super) struct History {
    group: Group,
    generation: u64,
    at: Point<Pixels>,
    search: Entity<TextInput>,
    results: Vec<String>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _listen: Subscription,
}

impl History {
    /// Resolve in one pass over the library, not one linear card lookup per
    /// result. Recheck on Enter as the input may have changed since paint.
    fn filter(&mut self, section: &super::recent::Section, s: &Sessions, cx: &App) {
        let query = self.search.read(cx).text().trim().to_lowercase();
        if query.is_empty() {
            self.results.clone_from(&section.cards);
        } else {
            let ids: HashSet<_> = section.cards.iter().map(String::as_str).collect();
            self.results = s
                .library()
                .cards
                .iter()
                .filter(|card| {
                    ids.contains(card.id.as_str()) && AgentSidebar::card_matches(s, card, &query)
                })
                .map(|card| card.id.clone())
                .collect();
        }
        self.selected = self.selected.min(self.results.len().saturating_sub(1));
    }
}

impl AgentSidebar {
    pub(super) fn open_group_history(
        &mut self,
        group: Group,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let search = cx.new(|cx| {
            let mut input = TextInput::new(tr("puppytwo.sidebar.search"), false, 120, window, cx);
            input.appearance = false;
            input.submit_on_enter = true;
            input
        });
        let listen = cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
            InputEvent::Changed => {
                if let Some(history) = &mut this.history {
                    history.selected = 0;
                    history.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            }
            InputEvent::Submit => {
                if let Some(h) = &mut this.history
                    && let Some(section) = this
                        .layout
                        .sections
                        .values()
                        .find(|section| section.key == h.group)
                {
                    h.filter(section, this.sessions.read(cx), cx);
                    if let Some(id) = h.results.get(h.selected).cloned() {
                        this.choose_history(&id, window, cx);
                    }
                }
            }
        });
        search.read(cx).focus_handle(cx).focus(window, cx);
        self.history = Some(History {
            group,
            generation: self.sessions.read(cx).context().generation(),
            at,
            search,
            results: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _listen: listen,
        });
        cx.notify();
    }

    fn choose_history(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.history.take() else { return };
        if self.sessions.read(cx).context().is_current(h.generation)
            && h.results.iter().any(|key| key == id)
        {
            self.show_card(id, None, window, cx);
        }
        cx.notify();
    }

    fn history_action(
        &mut self,
        action: HistoryAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(h) = &mut self.history else { return };
        if h.search.update(cx, |input, cx| input.composing(window, cx)) {
            cx.propagate();
            return;
        }
        match action {
            HistoryAction::Dismiss => {
                self.history = None;
                window.blur(cx);
            }
            HistoryAction::Next | HistoryAction::Previous => {
                let n = h.results.len();
                if n == 0 {
                    return;
                }
                h.selected = if matches!(action, HistoryAction::Next) {
                    (h.selected + 1) % n
                } else {
                    (h.selected + n - 1) % n
                };
                h.scroll.scroll_to_item(h.selected, ScrollStrategy::Nearest);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn render_group_history(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let h = self.history.as_mut()?;
        let s = self.sessions.read(cx);
        let section = self
            .layout
            .sections
            .values()
            .find(|section| section.key == h.group);
        let Some(section) = section.filter(|_| s.context().is_current(h.generation)) else {
            self.history = None;
            return None;
        };
        h.filter(section, s, cx);
        let n = h.results.len();
        let t = cx.palette();
        let stride = theme::control();
        let height = (n.min(10) as f32 * stride)
            .min((f32::from(window.viewport_size().height) - stride * 4.).max(stride));
        let header = v_flex()
            .w_full()
            .min_w_0()
            .px(px(visuals::spacing().normal))
            .py(px(visuals::spacing().tight))
            .text_color(t.ink_secondary())
            .text_size(px(theme::ty().left.meta))
            .child(div().truncate().child(section.name.clone()))
            .child(
                div()
                    .debug_selector(|| "agent-sidebar-history-search".into())
                    .h(px(stride))
                    .child(h.search.clone()),
            );
        let results = uniform_list(
            "agent-sidebar-history-results",
            n,
            cx.processor(move |sidebar, range: std::ops::Range<usize>, _, cx| {
                let s = sidebar.sessions.read(cx);
                let t = cx.palette();
                range
                    .filter_map(|i| {
                        let h = sidebar.history.as_ref()?;
                        let id = h.results.get(i)?.clone();
                        let card = s.library().card(&id)?;
                        let info = sidebar.card_presentation(s, card, cx);
                        let selector = format!("agent-sidebar-history-card-{id}");
                        Some(
                            h_flex()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .w_full()
                                .min_w_0()
                                .h(px(stride))
                                .items_center()
                                .gap(px(visuals::spacing().normal))
                                .px(px(visuals::spacing().normal))
                                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                                .when(i == h.selected, |d| d.bg(t.hover))
                                .hover(move |d| d.bg(t.hover))
                                .cursor(theme::clickable_cursor())
                                .text_size(px(theme::ty().left.content))
                                .text_color(t.sidebar_text)
                                .children(info.show_session_icon.then(|| {
                                    info.provider_glyph(
                                        info.agent_icon_key.as_deref(),
                                        ROW_MARK,
                                        &t,
                                    )
                                }))
                                .child(info.title_element(i, &t))
                                .when_some(info.mark, |d, m| {
                                    d.child(Self::status_mark(
                                        m,
                                        &format!("history-{id}"),
                                        STATUS_MARK,
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_history(&id, window, cx)
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&h.scroll)
        .w_full()
        .h(px(height));
        let weak = cx.weak_entity();
        let menu = Menu::new("agent-sidebar-group-history")
            .variant(MenuVariant::SidebarAction)
            .w(px(320.).min(window.viewport_size().width - px(24.)))
            .header(header)
            .when(n != 0, |m| m.child_element(results))
            .when(n == 0, |m| {
                m.child_element(
                    div()
                        .p(px(visuals::spacing().normal))
                        .text_color(t.ink_tertiary())
                        .child(tr("puppytwo.sidebar.noMatches")),
                )
            });
        Some(
            AnchoredMenu::new(
                "agent-sidebar-history-anchor",
                h.at,
                div()
                    .capture_action(cx.listener(|s, _: &Escape, w, cx| {
                        s.history_action(HistoryAction::Dismiss, w, cx)
                    }))
                    .capture_action(cx.listener(|s, _: &crate::app::command::Escape, w, cx| {
                        s.history_action(HistoryAction::Dismiss, w, cx)
                    }))
                    .capture_action(cx.listener(|s, _: &MoveUp, w, cx| {
                        s.history_action(HistoryAction::Previous, w, cx)
                    }))
                    .capture_action(cx.listener(|s, _: &MoveDown, w, cx| {
                        s.history_action(HistoryAction::Next, w, cx)
                    }))
                    .child(menu),
            )
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.history = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }
}
