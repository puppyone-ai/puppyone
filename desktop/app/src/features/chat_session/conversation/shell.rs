//! Single canonical outer layout (`ChatSessionShell`) rendered by
//! [`super::UnifiedChatConversation`] across Local, Remote, and Cloud sessions.
//!
//! The selected template sets shared column metrics. The host retains
//! the header, status, scrolling transcript, approval and composer lifetimes.
use super::TranscriptView;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use po_ui_templates::surface::{Region, Slot};

/// Outer presentation shell for an active chat session.
pub struct ChatSessionShell {
    skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    header: Option<AnyElement>,
    status_items: Vec<AnyElement>,
    transcript: Entity<TranscriptView>,
    empty_state: Option<AnyElement>,
    dock_banners: Vec<AnyElement>,
    footer: Option<AnyElement>,
    show_dock: bool,
    readonly: bool,
    announcer: Option<AnyElement>,
}

impl ChatSessionShell {
    pub(crate) fn skin(
        mut self,
        skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    ) -> Self {
        self.skin = skin;
        self
    }

    /// Starts a chat shell around the shared transcript stage.
    ///
    /// Note: `TranscriptView` places its own `.cached(fill())` boundary around
    /// `TranscriptListView` while keeping scroll-reactive overlays (fading
    /// vertical scrollbar, top fade, "Jump to latest") as an uncached sibling so
    /// scrollbar animations never stall and never re-render transcript rows.
    pub fn new(transcript: Entity<TranscriptView>) -> Self {
        Self {
            skin: crate::features::ui_templates::official(),
            header: None,
            status_items: Vec::new(),
            transcript,
            empty_state: None,
            dock_banners: Vec::new(),
            footer: None,
            show_dock: true,
            readonly: false,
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

    pub(super) fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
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

        let layout = self.skin.root(Region::Layout);
        let status_region = (!self.status_items.is_empty()).then(|| {
            v_flex()
                .w_full()
                .flex_shrink_0()
                .px(px(self.skin.gutter()))
                .when_some(layout.find(Slot::StatusRegion), |d, n| {
                    n.paint.apply(d, false)
                })
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .max_w(px(self.skin.width()))
                        .mx_auto()
                        .gap(px(6.))
                        .children(self.status_items),
                )
        });

        // Only the ordinary composer floats. Keep empty-state centring, status
        // prompts, blocking decisions and custom template slots in normal flow.
        let floating = self.show_dock
            && !self.readonly
            && self.empty_state.is_none()
            && self.dock_banners.is_empty()
            && self.skin.floating_composer();
        let mut probe = TranscriptView::dock_probe(&self.transcript, floating, cx);
        let conversation = div()
            .relative()
            .flex_1()
            .min_h_0()
            .when(!floating, |d| d.children(probe.take()))
            .child(self.transcript)
            .children(self.empty_state);

        let dynamic = self.skin.chat_layout();
        let dock = self.show_dock.then(|| {
            let fill = self.skin.fill_composer();
            let mut column = v_flex()
                .when(fill, |d| d.flex_1().min_h_0())
                .w_full()
                .min_w_0()
                .max_w(px(self.skin.composer_width()))
                .mx_auto()
                .gap(px(8.))
                .children(self.dock_banners);
            if let Some(footer) = self.footer {
                column = column.child(footer);
            }
            v_flex()
                .debug_selector(|| "agent-dock".into())
                .when(floating, |d| {
                    d.absolute().bottom_0().left_0().children(probe.take())
                })
                .when(fill, |d| d.h_full().min_h_0())
                .w_full()
                .flex_shrink_0()
                .px(px(self.skin.gutter()))
                .when_some(layout.find(Slot::Dock), |d, n| n.paint.apply(d, false))
                // A full-height or explicitly positioned portable dock owns
                // the bottom edge. Older SDKs also supplied an explicit margin.
                .when(
                    fill || self
                        .skin
                        .composer_style()
                        .is_some_and(|s| s.mb != 0. || s.compact == Some(true)),
                    |d| d.pb_0(),
                )
                .child(column)
        });

        let beside = layout.children.iter().any(|n| n.slot == Slot::Row);
        let mut header = self.header;
        let mut status = status_region.map(IntoElement::into_any_element);
        let mut transcript = Some(conversation.min_w_0().into_any_element());
        let mut dock = dock.map(IntoElement::into_any_element);
        let children = if let Some(scene) = dynamic {
            use po_ui_templates::ui::Kind;
            vec![crate::features::ui_templates::draw_scene(
                scene,
                None,
                |kind| match kind {
                    Kind::TaskBar => header.take(),
                    Kind::Status => status.take(),
                    Kind::Stream => transcript.take(),
                    Kind::Composer => dock.take(),
                    _ => None,
                },
            )]
        } else {
            crate::features::ui_templates::children(layout, |n| match n.slot {
                Slot::TaskBar if beside => header.take().map(|h| {
                    div()
                        .w(px(244.))
                        .max_w(relative(0.45))
                        .min_w_0()
                        .overflow_hidden()
                        .child(h)
                        .into_any_element()
                }),
                Slot::TaskBar => header.take(),
                Slot::StatusRegion => status.take(),
                Slot::Transcript => transcript.take(),
                Slot::Dock => dock.take(),
                // Empty state shares the native transcript viewport.
                _ => None,
            })
        };
        layout
            .paint
            .without_background()
            .apply(v_flex(), false)
            .id("agent-chat-panel")
            .debug_selector(|| "agent-chat-panel".into())
            .key_context("AgentChatPanel")
            .size_full()
            .min_h_0()
            .relative()
            .bg(
                if self.skin.has_background(Region::Workbench)
                    && !self.skin.has_background(Region::Layout)
                {
                    theme::alpha(t.agent(), 0.72)
                } else {
                    t.agent()
                },
            )
            .children(self.skin.background(Region::Layout))
            .text_size(px(theme::ty().left.content))
            .text_color(t.text)
            .children(children)
            .children(self.announcer)
    }
}
