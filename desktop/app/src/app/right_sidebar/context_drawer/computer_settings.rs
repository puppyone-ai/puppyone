//! Inline Computer Settings overview and quick actions for `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::theme::visuals;
use crate::{
    features::{cloud::DeleteUnavailable, screen::ScreenState, settings::AdeFilesView},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, ComputerBanner, ComputerMark, Icon},
        livery::LiverySurface,
    },
};
use po_client::cloud_access::{livery::LiverySpec, computers::sandbox::SandboxError};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::{Disableable as _, Sizable as _},
};

impl ContextDrawer {
    fn delete_permission_hint(&self, reason: DeleteUnavailable, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .flex_wrap()
            .px(px(visuals::spacing().content))
            .gap(px(visuals::spacing().normal))
            .text_size(px(theme::ty().left.meta))
            .text_color(cx.palette().muted)
            .child(tr(reason.reason_key()))
            .when(reason == DeleteUnavailable::Unavailable, |row| {
                row.child(
                    Button::new("inspector-retry-permissions")
                        .variant(ButtonVariant::Outline)
                        .label(tr("puppytwo.computer.retryPermissions"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            let enabled = crate::features::flags::cloud_enabled(&s.preferences, cx);
                            if let Some(catalog) = &s.cloud_catalog {
                                catalog.update(cx, |c, cx| c.ensure(enabled, true, cx));
                            }
                        })),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_settings_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        let computer = self.resolve_computer(cx);
        let t = cx.palette();
        let ty = theme::ty();
        let a = crate::features::chat_session::AgentTheme::new(&t);
        let colors = t.drawer_colors();
        let zebra = colors.settings_row;
        let screen = self.context.machine_screen.read(cx);
        let screen_plan_required = computer.hosted && screen.screen_plan_required();
        let can_install_screen = computer.hosted && screen.can_install_screen(cx);
        let installing_screen = computer.hosted && screen.is_installing_screen();
        let install_error = computer
            .hosted
            .then(|| screen.last_install_error())
            .flatten();
        let screen_status = if screen.entry_available(cx) {
            if screen.state(cx) == ScreenState::Running {
                tr("puppytwo.inspector.statusRunning")
            } else {
                tr("puppytwo.inspector.screenReady")
            }
        } else if screen_plan_required {
            tr("puppytwo.inspector.screenLocked")
        } else if installing_screen {
            tr("puppytwo.inspector.activatingScreen")
        } else if can_install_screen {
            tr("puppytwo.inspector.screenNotActivated")
        } else {
            tr("puppytwo.inspector.screenUnavailable")
        };
        let remote = self.remote_device(cx);
        let remote_online = remote.as_ref().map(|id| {
            crate::features::computers::current(cx)
                .is_some_and(|c| c.other_device(id).is_some_and(|host| c.reachable(host, cx)))
        });
        let status_label = if let Some(online) = remote_online {
            tr(if online {
                "hosts.catalog.online"
            } else {
                "hosts.catalog.offline"
            })
        } else if computer.hosted {
            tr("puppytwo.inspector.statusRunning")
        } else {
            tr("puppytwo.inspector.statusThisComputer")
        };

        let kv_row = |idx: usize, key_label: &str, value: AnyElement| {
            h_flex()
                .w_full()
                .h(px(drawer_metrics.settings.row))
                .px(px(visuals::spacing().content))
                .gap(px(visuals::spacing().content))
                .items_center()
                .rounded(px(visuals::corners().field))
                .when(idx % 2 == 1, |d| d.bg(zebra))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(ty.left.content))
                        .line_height(px(ty.left.line_height))
                        .text_color(t.text)
                        .child(key_label.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(drawer_metrics.widths.settings_value))
                        .text_size(px(ty.left.meta))
                        .line_height(px(ty.right.caption_line_height))
                        .text_color(t.muted)
                        .child(value),
                )
        };

        let status_val = h_flex()
            .gap(px(visuals::spacing().inline))
            .items_center()
            .when(remote_online.unwrap_or(computer.running), |d| {
                d.child(
                    div()
                        .size(px(drawer_metrics.controls.status))
                        .rounded_full()
                        .bg(t.success),
                )
            })
            .child(status_label.to_owned())
            .into_any_element();

        let can_customize = remote.is_none()
            && self
                .sessions
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .is_some();
        let resolved_banner = computer
            .identity
            .resolved_banner(&computer.key, computer.hosted);

        // A local computer has no Cloud action: files reach a Cloud
        // computer only by uploading them there.
        let cloud_action = computer.hosted.then(|| {
            Button::new("inspector-settings-cloud")
                .variant(ButtonVariant::Outline)
                .icon(Icon::new("monitor").with_size(px(drawer_metrics.controls.action_icon)))
                .label(tr("puppytwo.inspector.cloudComputerSettings"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ContextDrawerEvent::OpenCloudComputerSettings);
                }))
        });

        let connect_chat = computer.hosted.then(|| {
            let project = computer.key.clone();
            h_flex()
                .flex_shrink_0()
                .debug_selector(|| "inspector-connect-chat".into())
                .child(
                    Button::new("inspector-connect-chat")
                        .variant(ButtonVariant::Outline)
                        .icon(
                            Icon::new("message-circle")
                                .with_size(px(drawer_metrics.controls.action_icon)),
                        )
                        .label(tr("native.chatApps.integrations"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ContextDrawerEvent::ConnectChatApp {
                                project: project.clone(),
                            });
                        })),
                )
        });
        let project_action = Button::new("inspector-settings-project")
            .variant(ButtonVariant::Outline)
            .icon(
                Icon::new("sliders-horizontal").with_size(px(drawer_metrics.controls.action_icon)),
            )
            .label(tr("shell.navigation.projectSettings"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ContextDrawerEvent::OpenProjectSettings);
            }));

        let current_view = self.files_browser.read(cx).view_mode(cx);
        let seg_bg = colors.field;
        let mut files_view_control = h_flex()
            .id("inspector-settings-files-view")
            .p(px(visuals::spacing().micro))
            .gap(px(visuals::spacing().stroke))
            .rounded(px(visuals::corners().card))
            .bg(seg_bg)
            .items_center();
        for (mode, id, icon_name, label_key) in [
            (
                AdeFilesView::Grid,
                "inspector-settings-view-grid",
                "layout-grid",
                "ade.files.view.icons",
            ),
            (
                AdeFilesView::List,
                "inspector-settings-view-list",
                "list",
                "ade.files.view.list",
            ),
            (
                AdeFilesView::Tree,
                "inspector-settings-view-tree",
                "list-tree",
                "ade.files.view.outline",
            ),
        ] {
            let active = current_view == mode;
            let active_bg = if t.dark { t.selected } else { t.canvas };
            files_view_control = files_view_control.child(
                h_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .h(px(drawer_metrics.controls.compact))
                    .px(px(visuals::spacing().control))
                    .gap(px(visuals::spacing().tight))
                    .items_center()
                    .rounded(px(visuals::corners().button))
                    .when(active, |d| d.bg(active_bg))
                    .cursor(theme::clickable_cursor())
                    .text_size(px(ty.right.micro))
                    .line_height(px(ty.right.micro_line_height))
                    .text_color(if active { t.text } else { t.muted })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.files_browser
                            .update(cx, |fb, cx| fb.set_view_mode(mode, cx));
                        cx.notify();
                    }))
                    .child(
                        Icon::new(icon_name)
                            .with_size(px(drawer_metrics.controls.secondary_icon))
                            .stroke(drawer_metrics.lines.icon)
                            .color(if active { t.text } else { t.muted }),
                    )
                    .child(tr(label_key)),
            );
        }

        use po_ui_templates::surface::{Region, Slot};
        let mut rows = v_flex()
            .w_full()
            .child(kv_row(
                0,
                tr("puppytwo.inspector.fieldName"),
                div()
                    .truncate()
                    .child(computer.label.clone())
                    .into_any_element(),
            ))
            .child(kv_row(1, tr("puppytwo.inspector.fieldStatus"), status_val))
            .child(kv_row(
                2,
                tr("puppytwo.inspector.fieldWorkspace"),
                div()
                    .truncate()
                    .child(computer.workspace_label)
                    .into_any_element(),
            ));
        let mut next_idx = 3;
        if computer.hosted {
            let screen_val = if screen_plan_required
                || matches!(
                    install_error,
                    Some(SandboxError::PlanRequired | SandboxError::HoursExhausted)
                ) {
                Button::new("inspector-upgrade-screen-inline")
                    .variant(ButtonVariant::Outline)
                    .label(tr("native.billing.reviewPlanAction"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ContextDrawerEvent::OpenPlanSettings);
                    }))
                    .into_any_element()
            } else if can_install_screen {
                Button::new("inspector-activate-screen-inline")
                    .variant(ButtonVariant::Outline)
                    .disabled(installing_screen)
                    .label(tr(if installing_screen {
                        "puppytwo.inspector.activatingScreen"
                    } else {
                        "puppytwo.inspector.activateScreen"
                    }))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ContextDrawerEvent::ActivateScreen);
                    }))
                    .into_any_element()
            } else {
                div().truncate().child(screen_status).into_any_element()
            };
            rows = rows.child(kv_row(
                next_idx,
                tr("puppytwo.inspector.screen"),
                screen_val,
            ));
            next_idx += 1;
            if let Some(err) = install_error {
                let err_msg = match err {
                    SandboxError::PlanRequired => tr("cloud.settings.computer.planRequired"),
                    SandboxError::HoursExhausted => tr("cloud.message.workspace-hours-exhausted"),
                    SandboxError::Busy => tr("cloud.settings.computer.workbenchBusy"),
                    SandboxError::Failed => tr("cloud.settings.computer.failed"),
                };
                rows = rows.child(
                    div()
                        .id("inspector-screen-install-error")
                        .debug_selector(|| "inspector-screen-install-error".into())
                        .px(px(visuals::spacing().content))
                        .py(px(visuals::spacing().inline))
                        .text_size(px(ty.right.caption))
                        .line_height(px(ty.right.caption_line_height))
                        .text_color(t.danger)
                        .child(err_msg),
                );
            } else if installing_screen {
                rows = rows.child(
                    div()
                        .id("inspector-screen-installing")
                        .debug_selector(|| "inspector-screen-installing".into())
                        .px(px(visuals::spacing().content))
                        .py(px(visuals::spacing().inline))
                        .text_size(px(ty.right.caption))
                        .line_height(px(ty.right.caption_line_height))
                        .text_color(t.muted)
                        .child(tr("cloud.settings.computer.installing")),
                );
            }
        }
        if let Some(device) = &remote
            && let Some(host) =
                crate::features::computers::current(cx).and_then(|c| c.other_device(device))
        {
            let mut paths = host.readable_projects().peekable();
            if paths.peek().is_none() {
                rows = rows.child(kv_row(
                    next_idx,
                    tr("puppytwo.inspector.files"),
                    div().child(tr("hosts.paths.none")).into_any_element(),
                ));
                next_idx += 1;
            }
            for folder in paths {
                let permission = if folder.agent() {
                    tr("hosts.agent.filesAndAgent")
                } else if folder.writable() {
                    tr("hosts.catalog.editable")
                } else {
                    tr("hosts.catalog.readOnly")
                };
                rows = rows.child(kv_row(
                    next_idx,
                    &host.path_label(folder),
                    div().child(permission).into_any_element(),
                ));
                next_idx += 1;
            }
        }
        let mut sections = vec![(Slot::ComputerDetails, rows.into_any_element())];
        sections.push((
            Slot::FilePreferences,
            kv_row(
                next_idx,
                tr("puppytwo.inspector.fieldFilesView"),
                files_view_control.into_any_element(),
            )
            .into_any_element(),
        ));
        next_idx += 1;

        if can_customize {
            let banner_chip: AnyElement = match resolved_banner {
                ComputerBanner::Livery { family, seed } => div()
                    .w(px(drawer_metrics.settings.banner_width))
                    .h(px(drawer_metrics.settings.banner_height))
                    .rounded(px(visuals::corners().chip))
                    .overflow_hidden()
                    .child(
                        LiverySurface::new(LiverySpec { family, seed })
                            .rounded(4.)
                            .preview_mode(true),
                    )
                    .into_any_element(),
                ComputerBanner::Color { color } => {
                    let s = theme::computer_banner_surface(color, a.canvas, t.text, t.dark);
                    div()
                        .w(px(drawer_metrics.settings.banner_width))
                        .h(px(drawer_metrics.settings.banner_height))
                        .rounded(px(visuals::corners().chip))
                        .bg(s.bg)
                        .into_any_element()
                }
                ComputerBanner::Neutral => div()
                    .w(px(drawer_metrics.settings.banner_width))
                    .h(px(drawer_metrics.settings.banner_height))
                    .rounded(px(visuals::corners().chip))
                    .bg(colors.settings_banner)
                    .into_any_element(),
            };
            let hover_bg = t.hover;
            sections.push((
                Slot::AppearanceSettings,
                h_flex()
                    .id("inspector-settings-appearance")
                    .debug_selector(|| "inspector-settings-appearance".into())
                    .w_full()
                    .h(px(drawer_metrics.settings.appearance_row))
                    .px(px(visuals::spacing().content))
                    .gap(px(visuals::spacing().content))
                    .items_center()
                    .rounded(px(visuals::corners().field))
                    .when(next_idx % 2 == 1, |d| d.bg(zebra))
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(
                        cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenAppearance)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(ty.left.content))
                            .line_height(px(ty.left.line_height))
                            .text_color(t.text)
                            .child(tr("settings.appearance.title")),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap(px(visuals::spacing().control))
                            .items_center()
                            .child(
                                ComputerMark::from_identity(&computer.identity)
                                    .size(drawer_metrics.settings.mark)
                                    .still(true),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.left.meta))
                                    .line_height(px(ty.right.caption_line_height))
                                    .text_color(t.muted)
                                    .child(tr(computer.identity.shape.label_key())),
                            )
                            .child(banner_chip)
                            .child(
                                Icon::new("chevron-right")
                                    .with_size(px(drawer_metrics.controls.secondary_icon))
                                    .stroke(drawer_metrics.lines.action)
                                    .color(t.muted),
                            ),
                    )
                    .into_any_element(),
            ));
        }

        if remote.is_none() {
            sections.push((
                Slot::ComputerActions,
                h_flex()
                    .w_full()
                    .pt(px(visuals::spacing().panel))
                    .px(px(visuals::spacing().content))
                    .gap(px(visuals::spacing().normal))
                    .flex_wrap()
                    .children(cloud_action)
                    .children(connect_chat)
                    .child(project_action)
                    .into_any_element(),
            ));
        }

        if computer.hosted
            && let Some(catalog) = self.cloud_catalog.as_ref()
            && !catalog.read(cx).is_creating(&computer.key)
        {
            let permission = catalog.read(cx).delete_permission(&computer.key, cx);
            let reason = permission.as_ref().err().copied();
            let color = if permission.is_ok() {
                t.danger
            } else {
                t.muted
            };
            let delete_name = computer.label.clone();
            let danger_hover = colors.danger_hover;
            sections.push((
                Slot::DeleteComputer,
                div()
                    .w_full()
                    .mt(px(visuals::spacing().panel))
                    .pt(px(visuals::spacing().section))
                    .px(px(visuals::spacing().micro))
                    .border_t_1()
                    .border_color(t.divider)
                    .child(
                        h_flex()
                            .id("inspector-settings-delete-computer")
                            .debug_selector(|| "inspector-settings-delete-computer".into())
                            .w_full()
                            .h(px(drawer_metrics.settings.row))
                            .px(px(visuals::spacing().content))
                            .gap(px(visuals::spacing().normal))
                            .items_center()
                            .rounded(px(visuals::corners().field))
                            .text_size(px(ty.left.content))
                            .line_height(px(ty.left.line_height))
                            .text_color(color)
                            .when_some(permission.ok(), |row, management| {
                                row.cursor(theme::clickable_cursor())
                                    .hover(move |s| s.bg(danger_hover))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(ContextDrawerEvent::DeleteCloudComputer {
                                            management: management.clone(),
                                            name: delete_name.clone(),
                                        });
                                    }))
                            })
                            .child(
                                Icon::new("trash-2")
                                    .with_size(px(drawer_metrics.controls.action_icon))
                                    .stroke(drawer_metrics.lines.action)
                                    .color(color),
                            )
                            .child(tr("puppytwo.computer.delete")),
                    )
                    .when_some(reason, |section, reason| {
                        section.child(self.delete_permission_hint(reason, cx))
                    })
                    .into_any_element(),
            ));
        }

        let skin = self.files_browser.read(cx).skin.clone();
        let content = if let Some(root) = skin.custom(Region::ComputerSettings) {
            crate::features::ui_templates::group(root)
                .w_full()
                .flex_none()
                .children(crate::features::ui_templates::controls(root, sections))
        } else {
            v_flex()
                .w_full()
                .px(px(visuals::spacing().normal))
                .pt(px(visuals::spacing().normal))
                .pb(px(visuals::spacing().panel))
                .children(sections.into_iter().map(|(_, el)| el))
        };
        div()
            .size_full()
            .relative()
            .when(!skin.has_background(Region::ComputerSettings), |d| {
                d.bg(t.auxiliary())
            })
            .children(skin.background(Region::ComputerSettings))
            .child(
                div()
                    .id("inspector-computer-settings")
                    .debug_selector(|| "inspector-computer-settings".into())
                    .relative()
                    .size_full()
                    .overflow_y_scroll()
                    .child(content),
            )
            .into_any_element()
    }
}
