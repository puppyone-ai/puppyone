use super::*;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Button;
use gpui_kit::base::{h_flex, v_flex};
use po_ui_templates::surface::{Node, Slot};

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .id("template-panel")
            .debug_selector(|| "template-panel".into())
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(cx.palette().agent())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.focus.focus(w, cx)),
            );
        let Some(skin) = self.catalog.read(cx).panel(&self.package, &self.panel) else {
            return base.child(
                div()
                    .debug_selector(|| "panel-missing".into())
                    .p_4()
                    .child(t("workbench.panel.missing")),
            );
        };
        let root = &skin.panels[&self.panel].root;
        if root.find(Slot::Clock).is_some() {
            let ms = crate::clock::now_ms().rem_euclid(60_000);
            crate::ui::motion::redraw::redraw_at(
                std::time::Instant::now() + std::time::Duration::from_millis((60_020 - ms) as u64),
                window,
                cx,
            );
        }
        let web = root.find(Slot::WebView).is_some();
        let content = self.draw_node(root, true, cx);
        // The approval prompt and the OS webview stay on the supervised path.
        let content = if !web && let Some(render) = skin.regions.panel {
            let mut ui = po_ui_templates::native::PanelUi {
                inks: ui_templates::inks(&cx.palette()),
                id: self.panel.clone().into(),
                running: self.counts.running,
                waiting: self.counts.waiting,
                details: self.details,
                content: Some(content),
                new_chat: self.new_chat.clone(),
            };
            render(&mut ui)
        } else {
            content
        };
        base.children(ui_templates::background(root, skin.art.get("panels")))
            .child(
                div()
                    .size_full()
                    .relative()
                    .id("template-panel-body")
                    .when(!web, |d| d.overflow_y_scroll())
                    .when(web, |d| d.overflow_hidden())
                    .child(content),
            )
    }
}
impl PanelView {
    fn draw_node(&self, n: &Node, root: bool, cx: &mut Context<Self>) -> AnyElement {
        match n.slot {
            Slot::WebView => self.web_view(n, cx),
            Slot::Column | Slot::Row | Slot::Details => {
                let mut group = if n.slot == Slot::Row {
                    h_flex()
                } else {
                    v_flex()
                };
                if n.find(Slot::WebView).is_some() {
                    group = if root {
                        group.size_full()
                    } else {
                        group.flex_1().min_h_0()
                    };
                } else if root {
                    group = group.min_h_full().w_full();
                }
                group = group.min_w_0().gap(px(n.gap_px() as f32));
                if root {
                    group = n.paint.without_background().apply(group, false)
                } else {
                    group = n.paint.apply(group, false)
                }
                group
                    .children(
                        n.children
                            .iter()
                            .filter(|v| {
                                v.slot != Slot::Wallpaper
                                    && (v.slot != Slot::Details || self.details)
                            })
                            .map(|v| self.draw_node(v, false, cx)),
                    )
                    .into_any_element()
            }
            Slot::ToggleDetails => {
                let key = if self.details {
                    "workbench.panel.hide"
                } else {
                    "workbench.panel.show"
                };
                Button::new("panel-toggle")
                    .debug_selector(|| "panel-toggle".into())
                    .label(t(key))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.details = !s.details;
                        cx.notify()
                    }))
                    .into_any_element()
            }
            Slot::NewChat => {
                if let Some(open) = self.new_chat.clone() {
                    Button::new("panel-open-chat")
                        .debug_selector(|| "panel-open-chat".into())
                        .label(t("puppytwo.sidebar.newChat"))
                        .on_click(move |_, window, cx| open(window, cx))
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            _ => {
                let text = match n.slot {
                    Slot::Clock => chrono::Local::now().format("%H:%M").to_string(),
                    Slot::RunningCount => self.counts.running.to_string(),
                    Slot::WaitingCount => self.counts.waiting.to_string(),
                    _ => n.value.clone(),
                };
                let slot = n.slot;
                n.paint
                    .apply(
                        div()
                            .debug_selector(move || format!("panel-{slot:?}"))
                            .min_w_0()
                            .truncate(),
                        true,
                    )
                    .child(text)
                    .into_any_element()
            }
        }
    }
}
