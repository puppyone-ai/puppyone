//! In-place Cloud Computer Screen activation prompt inside `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::theme::visuals;
use crate::{
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Icon, Spinner},
    },
};
use po_client::cloud_access::computers::sandbox::SandboxError;
use gpui::{prelude::*, *};
use gpui_kit::{
    base::h_flex,
    component::{Disableable as _, Sizable as _},
};

impl ContextDrawer {
    /// whose desktop screen has not been activated yet. Clicking "Activate Screen"
    /// installs the desktop profile in place while preserving workspace files.
    pub(super) fn render_screen_activation(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty();
        let screen = self.context.machine_screen.read(cx);
        let has_target = screen.has_target();
        let activating = screen.is_installing_screen();
        let install_error = screen.last_install_error();
        let needs_plan =
            screen.screen_plan_required() || install_error == Some(SandboxError::PlanRequired);

        let badge_bg = t.drawer_colors().screen_badge;

        let exhausted = install_error == Some(SandboxError::HoursExhausted);
        let (title, detail) = if activating {
            (
                tr("puppytwo.inspector.activatingScreen"),
                tr("cloud.settings.computer.installing"),
            )
        } else if !has_target {
            (
                tr("puppytwo.inspector.connectingScreenTitle"),
                tr("puppytwo.inspector.connectingScreenDetail"),
            )
        } else if exhausted {
            (tr("native.billing.out"), tr("native.billing.hoursBody"))
        } else if needs_plan {
            (
                tr("puppytwo.inspector.unlockScreenTitle"),
                tr("puppytwo.inspector.activateScreenPlanDetail"),
            )
        } else {
            (
                tr("puppytwo.inspector.activateScreenTitle"),
                tr("puppytwo.inspector.activateScreenDetail"),
            )
        };

        use po_ui_templates::surface::{Region, Slot};
        let skin = self.files_browser.read(cx).skin.clone();
        let icon = div()
            .size(px(drawer_metrics.files.screen_badge))
            .rounded(px(visuals::corners().dialog))
            .bg(badge_bg)
            .border_1()
            .border_color(t.divider)
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new("monitor")
                    .with_size(px(drawer_metrics.files.screen_icon))
                    .stroke(drawer_metrics.lines.icon)
                    .color(t.muted),
            )
            .into_any_element();
        let heading = h_flex()
            .items_center()
            .justify_center()
            .gap(px(visuals::spacing().normal))
            .max_w(px(drawer_metrics.widths.message))
            .text_center()
            .text_size(px(ty.right.content))
            .line_height(px(ty.right.control_line_height))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text)
            .when(activating || !has_target, |d| {
                d.child(Spinner::new("inspector-screen-turning", t.divider, t.muted))
            })
            .child(div().min_w_0().child(title))
            .into_any_element();
        let body = div()
            .max_w(px(drawer_metrics.widths.screen_detail))
            .text_center()
            .text_size(px(ty.right.meta))
            .line_height(px(ty.right.meta_line_height))
            .text_color(t.muted)
            .child(detail)
            .into_any_element();
        let mut items = vec![
            (Slot::NoticeIcon, icon),
            (Slot::NoticeTitle, heading),
            (Slot::NoticeDetail, body),
        ];
        if has_target {
            let cta = if (needs_plan || exhausted) && !activating {
                Button::new("inspector-upgrade-screen")
                    .debug_selector(|| "inspector-upgrade-screen".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr("native.billing.reviewPlanAction"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ContextDrawerEvent::OpenPlanSettings);
                    }))
                    .into_any_element()
            } else {
                Button::new("inspector-activate-screen")
                    .debug_selector(|| "inspector-activate-screen".into())
                    .variant(ButtonVariant::Solid)
                    .disabled(activating)
                    .icon(Icon::new("monitor").with_size(px(drawer_metrics.controls.action_icon)))
                    .label(tr(if activating {
                        "puppytwo.inspector.activatingScreen"
                    } else {
                        "puppytwo.inspector.activateScreen"
                    }))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ContextDrawerEvent::ActivateScreen);
                    }))
                    .into_any_element()
            };
            items.push((
                Slot::NoticeAction,
                div()
                    .pt(px(visuals::spacing().tight))
                    .child(cta)
                    .into_any_element(),
            ));
        }

        if let Some(err) = install_error
            && !activating
            && !exhausted
            && err != SandboxError::PlanRequired
        {
            let err_msg = match err {
                SandboxError::PlanRequired => tr("cloud.settings.computer.planRequired"),
                SandboxError::HoursExhausted => tr("cloud.message.workspace-hours-exhausted"),
                SandboxError::Busy => tr("cloud.settings.computer.workbenchBusy"),
                SandboxError::Failed => tr("cloud.settings.computer.failed"),
            };
            items.push((
                Slot::NoticeError,
                div()
                    .id("inspector-screen-install-error")
                    .debug_selector(|| "inspector-screen-install-error".into())
                    .max_w(px(drawer_metrics.widths.screen_detail))
                    .pt(px(visuals::spacing().micro))
                    .text_center()
                    .text_size(px(ty.right.caption))
                    .line_height(px(ty.right.caption_line_height))
                    .text_color(t.danger)
                    .child(err_msg)
                    .into_any_element(),
            ));
        }

        // Legacy NativeBody packages get the same public layout as an omitted region.
        let view = if skin.custom(Region::ScreenActivation).is_some() {
            skin.page(Region::ScreenActivation, items)
        } else {
            crate::features::ui_templates::official().page(Region::ScreenActivation, items)
        };
        view.id("inspector-screen-activate")
            .debug_selector(|| "inspector-screen-activate".into())
            .into_any_element()
    }
}
