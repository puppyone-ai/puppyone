//! Unified status, readiness, error, and diagnostics cards rendered by
//! [`super::UnifiedChatConversation`] across Local, Remote, and Cloud sessions.
use crate::features::chat_session::AgentTheme;
use crate::localization::t;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Semantic emphasis tone for a [`StatusCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    /// Quiet neutral card (`border_subtle` / `control_surface`) for readiness
    /// and recovery notices.
    #[default]
    Neutral,
    /// Stronger attention card (`blocking_border` / `blocking_surface`) for
    /// actionable hosted or session errors.
    Blocking,
    /// Compact danger banner (soft red tint) for inline transient errors.
    Danger,
}

/// Optional collapsible diagnostics list embedded inside a [`StatusCard`].
pub struct DiagnosticsBlock {
    pub id: SharedString,
    pub selector: Option<SharedString>,
    pub open: bool,
    pub lines: Vec<String>,
    pub on_toggle: Handler,
}

/// Unified chat status / error card rendered inside [`super::ChatSessionShell`].
#[derive(IntoElement)]
pub struct StatusCard {
    tone: StatusTone,
    heading: String,
    description: Option<String>,
    diagnostics: Option<DiagnosticsBlock>,
    actions: Vec<AnyElement>,
}

impl StatusCard {
    pub fn new(heading: impl Into<String>) -> Self {
        Self {
            tone: StatusTone::Neutral,
            heading: heading.into(),
            description: None,
            diagnostics: None,
            actions: Vec::new(),
        }
    }

    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        let text = description.into();
        if !text.is_empty() {
            self.description = Some(text);
        }
        self
    }

    pub fn diagnostics(mut self, diagnostics: Option<DiagnosticsBlock>) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub fn actions(mut self, actions: Vec<AnyElement>) -> Self {
        self.actions = actions;
        self
    }
}

impl RenderOnce for StatusCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();

        let (border, bg, icon_color, py) = match self.tone {
            StatusTone::Neutral => (a.border_subtle, a.control_surface, a.text_muted, 10.),
            StatusTone::Blocking => (a.blocking_border, a.blocking_surface, a.text_muted, 10.),
            StatusTone::Danger => (
                theme::mix(palette.danger, palette.divider, 0.34),
                theme::alpha(palette.danger, 0.07),
                palette.danger,
                8.,
            ),
        };

        let heading_selector = format!("agent-status:{}", self.heading);
        let description_el = self.description.map(|description| {
            let described = format!("agent-status-detail:{description}");
            div()
                .debug_selector(move || described)
                .text_size(px(m.right.caption))
                .text_color(if self.tone == StatusTone::Danger {
                    a.text_subtle
                } else {
                    a.text_muted
                })
                .whitespace_normal()
                .child(description)
        });

        let diagnostics_el = self.diagnostics.map(|diag| {
            let toggle = diag.on_toggle;
            let open = diag.open;
            let mut trigger = h_flex()
                .id(ElementId::Name(diag.id))
                .gap(px(4.))
                .text_size(px(m.right.caption))
                .text_color(a.text_subtle)
                .cursor(theme::clickable_cursor())
                .child(
                    Icon::new(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .with_size(px(12.))
                    .color(a.text_subtle),
                )
                .child(t("agent.header.diagnostics"))
                .on_click(move |_, window, cx| toggle(window, cx));
            if let Some(sel) = diag.selector {
                trigger = trigger.debug_selector(move || sel.to_string());
            }
            v_flex()
                .mt(px(4.))
                .child(trigger)
                .when(open, |d| {
                    d.children(diag.lines.into_iter().map(|line| {
                        let selector = format!("agent-diagnostic:{line}");
                        div()
                            .debug_selector(move || selector)
                            .mt(px(2.))
                            .text_size(px(m.right.caption))
                            .text_color(a.text_subtle)
                            .whitespace_normal()
                            .child(line)
                    }))
                })
        });

        let body = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .when(self.tone != StatusTone::Danger, |d| {
                        d.font_weight(FontWeight::MEDIUM)
                    })
                    .when(self.tone == StatusTone::Danger, |d| {
                        d.text_size(px(m.right.caption))
                    })
                    .text_color(a.text)
                    .whitespace_normal()
                    .child(self.heading),
            )
            .children(description_el)
            .children(diagnostics_el);

        h_flex()
            .debug_selector(move || heading_selector)
            .w_full()
            .items_start()
            .gap(px(8.))
            .px(px(12.))
            .py(px(py))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(
                Icon::new("circle-alert")
                    .with_size(px(14.))
                    .stroke(1.8)
                    .color(icon_color),
            )
            .child(body)
            .when(!self.actions.is_empty(), |row| {
                row.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .flex_wrap()
                        .children(self.actions),
                )
            })
    }
}

/// Shared quiet reconnecting indicator (`refresh-cw` + `agent.lifecycle.reconnecting`)
/// used by both Local and Cloud sessions inside [`super::ChatSessionShell`].
pub fn reconnecting_notice(cx: &App) -> AnyElement {
    let palette = cx.palette();
    let a = AgentTheme::new(&palette);
    let m = theme::ty();
    h_flex()
        .debug_selector(|| "agent-status-reconnecting".into())
        .gap(px(6.))
        .text_size(px(m.right.caption))
        .text_color(a.text_subtle)
        .child(
            Icon::new("refresh-cw")
                .with_size(px(13.))
                .color(a.text_subtle),
        )
        .child(t("agent.lifecycle.reconnecting"))
        .into_any_element()
}
