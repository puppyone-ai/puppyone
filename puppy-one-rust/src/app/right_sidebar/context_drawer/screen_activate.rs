//! In-place Cloud Computer Screen activation prompt inside `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::{
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Icon},
    },
    workspace::cloud::sandbox::SandboxError,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::v_flex,
    component::{Disableable as _, Sizable as _},
};

impl ContextDrawer {
    /// whose desktop screen has not been activated yet. Clicking "Activate Screen"
    /// installs the desktop profile in place while preserving workspace files.
    pub(super) fn render_screen_activation(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty();
        let screen = self.context.cloud_screen.read(cx);
        let has_target = screen.has_target();
        let activating = screen.is_installing_screen();
        let install_error = screen.last_install_error();
        let needs_plan =
            screen.screen_plan_required() || install_error == Some(SandboxError::PlanRequired);

        let badge_bg = if t.dark {
            theme::alpha(t.text, 0.06)
        } else {
            theme::alpha(t.hover, 0.9)
        };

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

        let mut view = v_flex()
            .id("inspector-screen-activate")
            .debug_selector(|| "inspector-screen-activate".into())
            .size_full()
            .bg(t.canvas)
            .items_center()
            .justify_center()
            .p(px(28.))
            .gap(px(12.))
            .child(
                div()
                    .size(px(48.))
                    .rounded(px(12.))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(t.divider)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new("monitor")
                            .with_size(px(22.))
                            .stroke(1.5)
                            .color(t.muted),
                    ),
            )
            .child(
                div()
                    .max_w(px(280.))
                    .text_center()
                    .text_size(px(ty.right.content))
                    .line_height(px(ty.right.control_line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(300.))
                    .text_center()
                    .text_size(px(ty.right.meta))
                    .line_height(px(ty.right.meta_line_height))
                    .text_color(t.muted)
                    .child(detail),
            );

        if has_target {
            let cta = if needs_plan && !activating {
                Button::new("inspector-upgrade-screen")
                    .debug_selector(|| "inspector-upgrade-screen".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr("puppytwo.inspector.upgradeToEnableScreen"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ContextDrawerEvent::OpenPlanSettings);
                    }))
                    .into_any_element()
            } else {
                Button::new("inspector-activate-screen")
                    .debug_selector(|| "inspector-activate-screen".into())
                    .variant(ButtonVariant::Solid)
                    .disabled(activating)
                    .icon(Icon::new("monitor").with_size(px(13.5)))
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
            view = view.child(div().pt(px(4.)).child(cta));
        }

        if let Some(err) = install_error
            && !activating
            && err != SandboxError::PlanRequired
        {
            let err_msg = match err {
                SandboxError::PlanRequired => tr("cloud.settings.computer.planRequired"),
                SandboxError::Busy => tr("cloud.settings.computer.workbenchBusy"),
                SandboxError::Failed => tr("cloud.settings.computer.failed"),
            };
            view = view.child(
                div()
                    .id("inspector-screen-install-error")
                    .debug_selector(|| "inspector-screen-install-error".into())
                    .max_w(px(300.))
                    .pt(px(2.))
                    .text_center()
                    .text_size(px(ty.right.caption))
                    .line_height(px(ty.right.caption_line_height))
                    .text_color(t.danger)
                    .child(err_msg),
            );
        }

        view.into_any_element()
    }
}
