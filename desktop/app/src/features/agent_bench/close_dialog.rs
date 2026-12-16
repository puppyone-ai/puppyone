//! Port of `AuxiliaryWorkbenchCloseDialog` (`auxiliary-workbench-close-dialog.css`
//! over `DesktopDialog`). Closing a busy item asks first, in the copy of the
//! item's contribution (`AuxiliaryWorkbenchCloseAdapter.decide`).
use super::*;
use crate::localization::{t as tr, tf};
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, SurfaceFrame};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// `DesktopDialogSurface width={380}`.
const WIDTH: f32 = 380.;
/// `.desktop-dialog-backdrop` padding.
const INSET: f32 = 16.;

#[cfg(test)]
impl CloseCopy {
    pub(super) fn is_blocked(&self) -> bool {
        self.blocked
    }
}

impl AgentBench {
    /// The dialog of the `confirm` (or, while refused, `blocked`) decision
    /// for `tab`'s item.
    pub(super) fn close_copy(&self, tab: Id, cx: &App) -> Option<CloseCopy> {
        let content = self.project()?.content.get(&tab)?;
        let title = content.title(cx);
        Some(match content.item() {
            Some(item) => item.close_copy(self.close_reason == CloseDecision::Blocked, title),
            // Launchers never ask; the pixel lab's dialog shows over a chat.
            None => CloseCopy {
                title: tf("agent.closeDialog.activeTitle", &[("title", title.into())]),
                detail: tr("agent.closeDialog.activeDetail"),
                action: tr("common.action.close"),
                blocked: false,
            },
        })
    }
    /// Present the dialog for `tab`; the Cancel action takes initial focus
    /// (`data-desktop-dialog-initial-focus`).
    pub(super) fn request_close_confirmation(&mut self, tab: Id, cx: &mut Context<Self>) {
        self.confirm = Some(tab);
        self.close_reason = self
            .project()
            .and_then(|p| p.content.get(&tab))
            .and_then(Content::item)
            .map_or(CloseDecision::Close, |item| item.close_decision(cx));
        self.close_choice = 0;
        self.close_keyboard = false;
        self.close_focus_pending = true;
        cx.notify();
    }
    pub(super) fn dismiss_close(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        cx.notify();
    }
    fn cancel_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_close(cx);
        if self.content_visible {
            self.focus_active(window, cx);
        }
    }
    pub(super) fn close_prompt_current(&self, tab: Id, cx: &App) -> bool {
        let Some(content) = self.project().and_then(|p| p.content.get(&tab)) else {
            return false;
        };
        content.item().is_none_or(|item| {
            item.kind() != ItemKind::Chat || item.close_decision(cx) == self.close_reason
        })
    }
    fn confirm_close(&mut self, tab: Id, cx: &mut Context<Self>) {
        if self.confirm != Some(tab) || self.close_reason == CloseDecision::Blocked {
            return;
        }
        if !self.close_prompt_current(tab, cx) {
            self.dismiss_close(cx);
            return;
        }
        self.close(tab, true, cx);
    }
    /// Whether the window-level close dialog is up (gates native surfaces).
    pub fn dialog_open(&self) -> bool {
        self.confirm.is_some()
    }
    pub(super) fn render_close_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self.confirm?;
        let copy = self.close_copy(tab, cx)?;
        let t = cx.palette();
        let m = theme::ty();
        let viewport = window.viewport_size();
        let width = WIDTH.min(f32::from(viewport.width) - 2. * INSET);
        // `.desktop-workbench-close-dialog-icon.is-danger`.
        let danger_icon = theme::mix(t.danger, t.muted, 0.74);
        let header = h_flex()
            .items_center()
            .justify_between()
            .gap(px(visuals::spacing().panel))
            .pt(px(visuals::components().dialog.padding))
            .px(px(visuals::spacing().panel))
            .pb(px(visuals::spacing().inline))
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(visuals::spacing().normal))
                    .child(
                        div()
                            .size(px(18.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new("circle-alert")
                                    .large()
                                    .stroke(1.7)
                                    .color(danger_icon),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_color(t.muted)
                            .text_size(px(m.right.content))
                            .line_height(px(m.right.control_line_height))
                            .font_weight(FontWeight::MEDIUM)
                            .child(copy.title.clone()),
                    ),
            )
            .child(
                // `DesktopDialogCloseButton`: 24px, its cross drawn in a 12px box.
                gpui_kit::base::Button::new("workbench-close-dialog-dismiss")
                    .debug_selector(|| "workbench-close-dialog-dismiss".into())
                    .accessibility_label(tr("common.action.close"))
                    .size(px(24.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(visuals::corners().button))
                    .text_color(t.subtle)
                    .hover(|s| s.bg(t.active).text_color(t.muted))
                    .on_click(cx.listener(|s, _, window, cx| s.cancel_close(window, cx)))
                    .child(
                        svg()
                            .path("icons/dialog-close.svg")
                            .size(px(12.))
                            .text_color(t.subtle),
                    ),
            );
        let body = div()
            .pt(px(visuals::spacing().inline))
            .pr(px(visuals::spacing().panel))
            .pb(px(visuals::spacing().panel))
            .pl(px(visuals::spacing().anchor))
            .text_color(t.subtle)
            .text_size(px(m.right.meta))
            .line_height(px(m.right.meta_line_height))
            .child(copy.detail);
        let ring = |d: Stateful<Div>, on: bool| {
            d.when(on, |d| {
                d.shadow(vec![BoxShadow {
                    inset: false,
                    color: t.focus_ring.into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                }])
            })
        };
        let action = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(theme::control_compact()))
                .px(px(visuals::spacing().content))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(visuals::corners().button))
                .border_1()
                .text_size(px(m.right.meta))
                .line_height(px(visuals::lines().compact))
                .font_weight(FontWeight::MEDIUM)
        };
        // Neutral: `.po-button--neutral` is overridden in the features layer,
        // so it keeps its transparent face on hover.
        let cancel = ring(
            action("workbench-close-dialog-cancel")
                .border_color(theme::alpha(t.border, 0.))
                .text_color(t.muted)
                .on_click(cx.listener(|s, _, window, cx| s.cancel_close(window, cx)))
                .child(if copy.blocked {
                    copy.action
                } else {
                    tr("common.action.cancel")
                }),
            self.close_keyboard && self.close_choice == 0,
        );
        let confirm = ring(
            action("workbench-close-dialog-confirm")
                .border_color(theme::alpha(t.danger, 0.22))
                .bg(theme::alpha(t.danger, 0.10))
                .text_color(theme::mix(t.danger, t.text, 0.84))
                .hover(|s| {
                    s.border_color(theme::alpha(t.danger, 0.30))
                        .bg(theme::alpha(t.danger, 0.15))
                        .text_color(t.danger)
                })
                .on_click(cx.listener(move |s, _, _, cx| s.confirm_close(tab, cx)))
                .child(copy.action),
            self.close_keyboard && self.close_choice == 1,
        );
        let footer = h_flex()
            .justify_end()
            .items_center()
            .gap(px(visuals::spacing().inline))
            .px(px(visuals::spacing().panel))
            .pb(px(visuals::components().dialog.padding))
            // The footer's own `--po-overlay` fill equals the surface; GPUI
            // clips children to the rect, not the 10px corners, so it is not
            // repainted here.
            .child(cancel)
            .when(!copy.blocked, |f| f.child(confirm));
        let surface = SurfaceFrame::dialog("workbench-close-dialog")
            .radius(10.)
            .stroke(t.border_subtle)
            .absorb_mouse_down()
            .w(px(width))
            .child(header)
            .child(body)
            .child(footer);
        let backdrop = div()
            .id("workbench-close-dialog-backdrop")
            .track_focus(&self.close_focus)
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .p(px(INSET))
            .flex()
            .items_center()
            .justify_center()
            .bg(t.backdrop)
            .font_family(crate::theme::sans())
            // `dismissOnBackdrop`.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| s.dismiss_close(cx)),
            )
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => s.dismiss_close(cx),
                    "tab" | "left" | "right" => {
                        s.close_choice = if copy.blocked { 0 } else { 1 - s.close_choice };
                        s.close_keyboard = true;
                        cx.notify();
                    }
                    "enter" | "space" => {
                        if s.close_choice == 1 {
                            s.confirm_close(tab, cx);
                        } else {
                            s.dismiss_close(cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(surface);
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .position_mode(AnchoredPositionMode::Window)
                    .child(backdrop),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/agent_bench/close_dialog.rs"]
mod unit_tests;
