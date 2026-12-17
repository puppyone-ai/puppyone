//! Resolve the active tab exactly once. Only the frame owns bounds, focus
//! capture, split previews and drag handlers. Live items keep their entities.
use super::*;
use crate::theme::visuals;

impl AgentBench {
    pub(super) fn render_pane_content(
        &mut self,
        id: Id,
        active: Option<Id>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        match active.and_then(|tab| Some((tab, self.project()?.content.get(&tab)?))) {
            Some((tab, Content::Retained(item))) => {
                let item = item.clone();
                let title = item.title();
                if item.is_removed_provider() {
                    v_flex()
                        .p(px(visuals::spacing().wide))
                        .gap(px(visuals::spacing().section))
                        .child(title)
                        .child(
                            div()
                                .text_color(t.muted)
                                .child(crate::localization::t("native.agent.removed")),
                        )
                        .child(
                            div()
                                .text_color(t.subtle)
                                .child(crate::localization::t("native.agent.removedDetail")),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .p(px(visuals::spacing().wide))
                        .gap(px(visuals::spacing().section))
                        .child(title)
                        .child(
                            div()
                                .text_color(t.muted)
                                .child(crate::localization::t("native.agent.retainedDetail")),
                        )
                        .child(
                            h_flex().child(
                                Button::new(("resume-retained", tab))
                                    .variant(ButtonVariant::OutlinePrimary)
                                    .icon("rotate-ccw")
                                    .label(crate::localization::t(
                                        if matches!(item, RetainedItem::Terminal { .. }) {
                                            "terminal.launcher.shell.action"
                                        } else {
                                            "agent.readiness.reconnect"
                                        },
                                    ))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.reopen(id, tab, item.clone(), w, cx)
                                    })),
                            ),
                        )
                        .into_any_element()
                }
            }
            Some((_, Content::Item { item, .. })) => {
                div().size_full().child(item.view()).into_any_element()
            }
            Some((_, Content::Launcher)) => match self.host.clone() {
                Some(host) => {
                    let tab_root = active
                        .and_then(|tab| self.tab_root(tab).cloned())
                        .or_else(|| self.root().cloned());
                    let can_chat = tab_root.as_deref().map_or_else(
                        || self.can_create(ItemKind::Chat),
                        |r| self.can_create_for(r, ItemKind::Chat),
                    );
                    let can_terminal = tab_root.as_deref().map_or_else(
                        || self.can_create(ItemKind::Terminal),
                        |r| self.can_create_for(r, ItemKind::Terminal),
                    );
                    let context = LauncherContext {
                        skin: self.active_skin(),
                        group: id,
                        tab: active,
                        root: tab_root,
                        width,
                        can_chat,
                        can_terminal,
                        global: self.is_showing_global(),
                        ade_view: self.global_tabs,
                    };
                    host.launcher(context, window, cx)
                }
                None => div().into_any_element(),
            },
            None => match (self.pending_card.as_ref(), self.host.clone()) {
                (Some(pending), Some(host)) => host
                    .pending_view(pending, window, cx)
                    .unwrap_or_else(|| div().size_full().bg(t.agent()).into_any_element()),
                _ => div().size_full().bg(t.agent()).into_any_element(),
            },
        }
    }
}
