//! Each card opens its own folder. Park the matching chat with the draft so
//! switching back restores unsent text, attachments, selection and undo history.
use super::{
    super::{TemplateStore, official_preview},
    draft::Draft,
    preset_name, presets,
    window::{Creative, Panel},
};
use crate::{
    features::{agent_bench::AgentBenchItem, chat_session::UnifiedChatItem},
    theme::{creative as fixed, template_color},
    ui::components::Icon,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::collections::BTreeMap;

const PER_PAGE: usize = 4;

#[derive(Default)]
pub(super) struct Styles {
    pub expanded: bool,
    page: Option<usize>,
    parked: BTreeMap<String, (Draft, Option<UnifiedChatItem>)>,
    opening: Option<Task<()>>,
}

impl Styles {
    pub fn close(&mut self) {
        for (_, (_, item)) in std::mem::take(&mut self.parked) {
            if let Some(item) = item {
                drop(item.commit_close());
            }
        }
    }
}

impl Creative {
    fn busy(&self, cx: &App) -> bool {
        self.chat.as_ref().is_some_and(|item| {
            let state = item.conversation().read(cx).controller().snapshot();
            state.running()
                || state.submitting
                || state.stopping
                || state.pending_request_id.is_some()
        })
    }

    pub(super) fn follow_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = super::current(&self.prefs.read(cx).state);
        if selected != self.initial
            && self.styles.opening.is_none()
            && !self.busy(cx)
            && self.panel == Panel::Board
        {
            self.initial = selected.to_owned();
            if self
                .draft
                .as_ref()
                .is_some_and(|d| d.style_key() == self.initial)
            {
                self.project(cx);
            } else {
                self.choose_style(self.initial.clone(), false, window, cx);
            }
        }
    }

    pub(super) fn choose_style(
        &mut self,
        id: String,
        expand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &self.draft else { return };
        if self.styles.opening.is_some() || self.busy(cx) || d.style_key() == id {
            return;
        }
        if let Some((draft, chat)) = self.styles.parked.remove(&id) {
            self.activate_style(draft, chat, expand, window, cx);
            return;
        }
        let root = d.root().to_owned();
        let task = cx.background_spawn(async move { Draft::open(&root, &id, false) });
        self.styles.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.styles.opening = None;
                if !s.busy(cx) {
                    match result {
                        Ok(draft) => s.activate_style(draft, None, expand, window, cx),
                        Err(error) => s.error = Some(error),
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn activate_style(
        &mut self,
        draft: Draft,
        chat: Option<UnifiedChatItem>,
        expand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_preview(cx);
        if let Some(previous) = self.draft.replace(draft) {
            if let Some(item) = &self.chat {
                item.conversation()
                    .update(cx, |c, cx| c.set_presentation(false, false, window, cx));
            }
            self.styles.parked.insert(
                previous.style_key().to_owned(),
                (previous, self.chat.take()),
            );
        }
        self.styles.expanded = expand;
        self.styles.page = None;
        self.panel = Panel::Board;
        self.error = None;
        self.changes = [false; 6];
        self.chat = chat;
        if let Some(item) = &self.chat {
            self.chats
                .set_roots(vec![self.draft.as_ref().unwrap().folder()]);
            item.conversation().update(cx, |c, cx| {
                c.set_presentation(true, true, window, cx);
                c.focus_composer(window, cx);
            });
            self.refresh_agent_rail(false, cx);
        } else {
            self.start_chat(window, cx);
        }
        self.project(cx);
    }

    pub(super) fn strip(&self, cx: &Context<Self>) -> Div {
        let store = self.templates.read(cx);
        let active = self.draft.as_ref().expect("loaded style").style_key();
        let mut ids: Vec<&str> = presets().collect();
        if store.creative_name(&self.initial).is_some() {
            ids.insert(0, &self.initial);
        }
        ids.extend(
            store
                .creative
                .saved
                .keys()
                .map(String::as_str)
                .filter(|id| *id != self.initial),
        );
        let last = (ids.len() - 1) / PER_PAGE;
        let page = self
            .styles
            .page
            .unwrap_or_else(|| ids.iter().position(|id| *id == active).unwrap_or(0) / PER_PAGE)
            .min(last);
        let blocked = self.styles.opening.is_some() || self.busy(cx);
        let arrow = |back: bool| {
            let (id, icon, dest) = if back {
                (
                    "creative-prev",
                    "chevron-left",
                    if page == 0 { last } else { page - 1 },
                )
            } else {
                ("creative-next", "chevron-right", (page + 1) % (last + 1))
            };
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(preset_label(store, ids[dest * PER_PAGE]))
                .flex_shrink_0()
                .w(px(22.))
                .h(px(40.))
                .justify_center()
                .cursor_pointer()
                .rounded(px(6.))
                .hover(|el| el.bg(template_color(fixed::HOVER)))
                .child(
                    Icon::new(icon)
                        .with_size(px(14.))
                        .color(template_color(fixed::ACTION)),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.styles.page = Some(dest);
                    s.styles.expanded = false;
                    cx.notify();
                }))
        };
        h_flex()
            .w_full()
            .px(px(6.))
            .py(px(9.))
            .gap(px(5.))
            .flex_shrink_0()
            .child(arrow(true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .grid()
                    .grid_cols(PER_PAGE as u16)
                    .gap(px(7.))
                    .children(
                        ids.iter()
                            .copied()
                            .skip(page * PER_PAGE)
                            .take(PER_PAGE)
                            .map(|id| {
                                let selected = id == active;
                                let name = preset_label(store, id);
                                let image = store
                                    .catalog
                                    .bundles
                                    .get(id)
                                    .and_then(|b| b.appearance(self.dark).preview.as_ref())
                                    .map(|a| a.image.clone())
                                    .or_else(|| official_preview(self.dark));
                                let key = format!("creative-style-{id}");
                                let id = id.to_owned();
                                v_flex()
                                    .id(SharedString::from(key.clone()))
                                    .debug_selector(move || key.clone())
                                    .role(Role::Button)
                                    .aria_label(name.clone())
                                    .min_w_0()
                                    .gap(px(3.))
                                    .items_center()
                                    .text_size(px(11.))
                                    .text_color(template_color(if selected {
                                        fixed::INK
                                    } else {
                                        fixed::CAPTION
                                    }))
                                    .when(selected, |v| v.font_weight(FontWeight::SEMIBOLD))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(48.))
                                            .p(px(2.))
                                            .rounded(px(7.))
                                            .border_1()
                                            .border_color(template_color(if selected {
                                                fixed::CHANGED
                                            } else {
                                                fixed::SWATCH_EDGE
                                            }))
                                            .bg(template_color(fixed::CARD))
                                            .overflow_hidden()
                                            .when_some(image, |tile, image| {
                                                tile.child(
                                                    img(image)
                                                        .size_full()
                                                        .rounded(px(4.))
                                                        .object_fit(ObjectFit::Cover),
                                                )
                                            }),
                                    )
                                    .child(div().max_w_full().truncate().child(name))
                                    .when(blocked && !selected, |v| v.opacity(0.55))
                                    .when(!blocked || selected, |v| {
                                        v.cursor_pointer()
                                            .hover(|v| v.text_color(template_color(fixed::CHANGED)))
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                if selected {
                                                    s.styles.expanded = !s.styles.expanded;
                                                    cx.notify();
                                                } else {
                                                    s.choose_style(id.clone(), true, w, cx);
                                                }
                                            }))
                                    })
                            }),
                    ),
            )
            .child(arrow(false))
    }
}

fn preset_label(store: &TemplateStore, id: &str) -> String {
    store
        .creative_name(id)
        .map(str::to_owned)
        .unwrap_or_else(|| preset_name(id))
}
