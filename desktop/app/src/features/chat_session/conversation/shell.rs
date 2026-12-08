//! Single canonical outer layout (`ChatSessionShell`) rendered by
//! [`super::UnifiedChatConversation`] across Local, Remote, and Cloud sessions.
//!
//! Enforces one column width (`CHAT_COLUMN_MAX`), one horizontal gutter
//! (`CHAT_GUTTER`), one dock bottom padding (`DOCK_BOTTOM_PADDING`), and one
//! vertical rhythm (`header → status → transcript(+empty) → dock`), making
//! cross-surface layout drift structurally impossible.
use super::super::{
    CHAT_COLUMN_MAX, CHAT_GUTTER, DOCK_BOTTOM_PADDING, DOCK_TOP_PADDING, STATUS_TOP_PADDING,
};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;

/// Outer presentation shell for an active chat session.
pub struct ChatSessionShell {
    header: Option<AnyElement>,
    status_items: Vec<AnyElement>,
    transcript: AnyElement,
    empty_state: Option<AnyElement>,
    dock_banners: Vec<AnyElement>,
    footer: Option<AnyElement>,
    show_dock: bool,
    announcer: Option<AnyElement>,
}

impl ChatSessionShell {
    /// Starts a chat shell around the shared transcript stage.
    ///
    /// Note: `TranscriptView` places its own `.cached(fill())` boundary around
    /// `TranscriptListView` while keeping scroll-reactive overlays (fading
    /// vertical scrollbar, top fade, "Jump to latest") as an uncached sibling so
    /// scrollbar animations never stall and never re-render transcript rows.
    pub fn new(transcript: impl IntoElement) -> Self {
        Self {
            header: None,
            status_items: Vec::new(),
            transcript: transcript.into_any_element(),
            empty_state: None,
            dock_banners: Vec::new(),
            footer: None,
            show_dock: true,
            announcer: None,
        }
    }

    /// Optional top collaboration / task bar above status cards and transcript.
    pub fn header(mut self, header: Option<AnyElement>) -> Self {
        self.header = header;
        self
    }

    /// Status, readiness, reconnect, or error cards above the transcript.
    pub fn status_items(mut self, items: Vec<AnyElement>) -> Self {
        self.status_items = items;
        self
    }

    /// Empty-conversation overlay centered over the transcript area.
    pub fn empty_state(mut self, empty: Option<AnyElement>) -> Self {
        self.empty_state = empty;
        self
    }

    /// Banners stacked immediately above the footer inside the bottom dock
    /// (approval/question docks, recovery cards, compute notices, handoff line).
    pub fn dock_banners(mut self, banners: Vec<AnyElement>) -> Self {
        self.dock_banners = banners;
        self
    }

    /// Primary bottom control: either the shared `ComposerView` or a
    /// `ReadOnlyTaskDock` for teammate-owned tasks.
    pub fn footer(mut self, footer: Option<AnyElement>) -> Self {
        self.footer = footer;
        self
    }

    /// Hides the entire bottom dock region (e.g., while local startup is still loading).
    pub fn show_dock(mut self, show: bool) -> Self {
        self.show_dock = show;
        self
    }

    /// Optional screen-reader live region (`role="status"`).
    pub fn announcer(mut self, announcer: Option<AnyElement>) -> Self {
        self.announcer = announcer;
        self
    }

    /// Builds the root `Stateful<Div>` so the owning adapter can attach GPUI
    /// key actions (`on_action`) and drag-and-drop handlers (`on_drop`) directly
    /// without duplicating any layout or spacing styles.
    pub fn build(self, cx: &App) -> Stateful<Div> {
        let t = cx.palette();

        let status_region = (!self.status_items.is_empty()).then(|| {
            v_flex()
                .w_full()
                .flex_shrink_0()
                .px(px(CHAT_GUTTER))
                .pt(px(STATUS_TOP_PADDING))
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .max_w(px(CHAT_COLUMN_MAX))
                        .mx_auto()
                        .gap(px(6.))
                        .children(self.status_items),
                )
        });

        let conversation = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.transcript)
            .children(self.empty_state);

        let dock = self.show_dock.then(|| {
            let mut column = v_flex()
                .w_full()
                .min_w_0()
                .max_w(px(CHAT_COLUMN_MAX))
                .mx_auto()
                .gap(px(8.))
                .children(self.dock_banners);
            if let Some(footer) = self.footer {
                column = column.child(footer);
            }
            v_flex()
                .debug_selector(|| "agent-dock".into())
                .w_full()
                .flex_shrink_0()
                .pt(px(DOCK_TOP_PADDING))
                .px(px(CHAT_GUTTER))
                .pb(px(DOCK_BOTTOM_PADDING))
                .child(column)
        });

        v_flex()
            .id("agent-chat-panel")
            .debug_selector(|| "agent-chat-panel".into())
            .key_context("AgentChatPanel")
            .size_full()
            .min_h_0()
            .bg(t.agent())
            .text_size(px(theme::ty().left.content))
            .text_color(t.text)
            .children(self.header)
            .children(status_region)
            .child(conversation)
            .children(dock)
            .children(self.announcer)
    }
}
