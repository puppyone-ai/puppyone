//! Independent sibling overlay view for scroll-reactive transcript chrome:
//! top edge fade (`fade.rs`), vertical scrollbar, and floating "Jump to latest"
//! pill.
//!
//! Isolating ALL scroll-reactive elements (especially the vertical `Scrollbar`,
//! which calls `window.request_animation_frame()` while fading in/out, and the
//! "Jump to latest" pill, which reads scroll offsets in `render()`) into a
//! sibling entity outside [`super::view::TranscriptView`] keeps `TranscriptView`
//! free of `render_read_offset` and `owner_animating` so `gpui-fast` stays on
//! `Decision::Composite` + `Mode::Extend` across every wheel frame.
use super::super::theme::AgentTheme;
use super::fade::transcript_top_fade;
use super::scroll_state::{ScrollBridge, should_show_jump_to_latest};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

type Handler = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

pub(super) struct JumpLatestOverlay {
    pub(super) fade: bool,
    list: ListState,
    scroll: ScrollBridge,
    on_jump: Handler,
}

impl JumpLatestOverlay {
    pub(super) fn new(
        list: ListState,
        scroll: ScrollBridge,
        on_jump: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            fade: true,
            list,
            scroll,
            on_jump: Rc::new(on_jump),
        }
    }
}

impl Render for JumpLatestOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_rows = self.scroll.has_rows();
        if !has_rows {
            return div().absolute().size_0().into_any_element();
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let offset_y = f32::from(self.list.scroll_px_offset_for_scrollbar().y);
        let max_y = f32::from(self.list.max_offset_for_scrollbar().y);
        if max_y <= 1. && !self.list.is_following_tail() {
            // A non-overflowing conversation has nowhere to scroll; keep
            // tail-following engaged so stray trackpad swipes never detach it.
            self.scroll.clear_unread();
            self.list.set_follow_mode(FollowMode::Tail);
        }
        let unread = self.scroll.unread();
        let jump_button = should_show_jump_to_latest(
            offset_y,
            max_y,
            unread,
            self.list.is_following_tail(),
            has_rows,
        )
        .then(|| {
            let label: SharedString = if unread > 0 {
                tf(
                    "agent.transcript.jumpLatestUnread",
                    &[("count", Arg::Number(unread as i64))],
                )
                .into()
            } else {
                t("agent.transcript.jumpLatest").into()
            };
            let surface = palette.panel_raised;
            let hover_surface = theme::mix(palette.panel_raised, palette.hover, 0.55);
            let shadows = vec![
                BoxShadow {
                    color: theme::alpha(palette.shadow, if palette.dark { 0.36 } else { 0.08 })
                        .into(),
                    offset: point(px(0.), px(3.)),
                    blur_radius: px(10.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: theme::alpha(palette.shadow, if palette.dark { 0.22 } else { 0.05 })
                        .into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ];
            let on_jump = self.on_jump.clone();
            let group = SharedString::from("agent-jump-latest-group");
            let button = gpui_kit::base::Button::new("agent-jump-latest")
                .accessibility_label(label)
                .group(group.clone())
                .debug_selector(|| "agent-jump-latest".into())
                .h(px(32.))
                .when(unread == 0, |d| d.w(px(32.)))
                .when(unread > 0, |d| {
                    d.px(px(visuals::spacing().block))
                        .gap(px(visuals::spacing().compact))
                })
                // Its soft shadow lifts it off the transcript; no outline.
                .rounded_full()
                .bg(surface)
                .shadow(shadows)
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_surface))
                .on_click(cx.listener(move |_, _, window, cx| {
                    on_jump(window, cx);
                    cx.notify();
                }))
                .child(
                    Icon::new("arrow-down")
                        .with_size(px(14.))
                        .stroke(1.8)
                        .color(a.text_muted)
                        .group_hover_color(group, a.text),
                )
                .when(unread > 0, |d| {
                    d.child(
                        div()
                            .text_size(px(visuals::conversation()
                                .map_or_else(|| visuals::labels().note, |t| t.unread)))
                            .line_height(px(visuals::lines().tag))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(a.text_muted)
                            .child(unread.to_string()),
                    )
                });
            div()
                .absolute()
                .bottom(px(14. + self.scroll.dock_height()))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(button)
        });

        div()
            .absolute()
            .inset_0()
            .when(self.fade, |d| {
                d.child(transcript_top_fade(&self.list, a.canvas))
            })
            .child(crate::ui::scrollbar::vertical(
                "agent-transcript-scrollbar",
                &self.list,
            ))
            .children(jump_button)
            .into_any_element()
    }
}
