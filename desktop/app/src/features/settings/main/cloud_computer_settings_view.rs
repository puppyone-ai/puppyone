//! Port of `CloudComputerSettings.tsx`: per-project `Desktop` and `Show screen`
//! choices backed by `GET /projects/{id}/workbench` and
//! `PUT /projects/{id}/workbench/sandbox`.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use po_client::application::computers::cloud::project::{
    CloudProject, ComputerSetting as SavingKey, ComputerSettings,
};
use po_client::cloud_access::computers::sandbox::{CloudSandbox, SandboxError};
use crate::{
    features::cloud::account,
    localization::t as tr,
    theme::{self, Theme, metric},
    ui::components::{ComputerIdentity, Icon, MutedRow, SettingsSection},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

#[derive(Default)]
pub(in crate::features::settings) struct ComputerPage {
    scope: Option<CloudProject>,
    pub(super) loaded: Option<ComputerSettings>,
    pub(super) saving: Option<SavingKey>,
    pub(super) error: Option<SandboxError>,
    task: Option<Task<()>>,
    pub(in crate::features::settings) label: Option<String>,
    pub(in crate::features::settings) identity: Option<ComputerIdentity>,
    pub(super) banner_expanded: bool,
}

impl ComputerPage {
    pub(super) fn clear(&mut self) {
        if let Some(scope) = self.scope.take() {
            scope.retire();
        }
        self.task = None;
        self.loaded = None;
        self.saving = None;
        self.error = None;
    }
}

impl Drop for ComputerPage {
    fn drop(&mut self) {
        if let Some(scope) = &self.scope {
            scope.retire();
        }
    }
}

impl SettingsWorkspaceSurface {
    /// Selecting a cloud tile must never switch the window's open project.
    fn computer_target(&self) -> Option<&str> {
        match (&self.page, &self.access_page) {
            (Page::OtherComputers, super::AccessPage::Cloud(id)) => Some(id),
            (Page::CloudComputer, _) => self.cloud_project.as_deref(),
            _ => None,
        }
    }

    fn computer_active(&self, scope: &CloudProject, cx: &App) -> bool {
        crate::features::flags::cloud_computer_settings_enabled(&self.preferences, cx)
            && self.computer_target().is_some_and(|project| {
                account::broker_and_binding(cx)
                    .is_some_and(|(_, login)| scope.matches(&login, project))
            })
    }

    pub(in crate::features::settings) fn follow_computer_account(&mut self, cx: &mut Context<Self>) {
        if self.computer_page.scope.as_ref().is_some_and(|scope| self.computer_active(scope, cx)) {
            return;
        }
        if self.computer_target().is_some() {
            self.load_cloud_computer(cx);
        } else {
            self.computer_page.clear();
        }
        cx.notify();
    }

    pub(in crate::features::settings) fn load_cloud_computer(&mut self, cx: &mut Context<Self>) {
        self.computer_page.clear();
        self.computer_page.banner_expanded = false;
        if !crate::features::flags::cloud_computer_settings_enabled(&self.preferences, cx) {
            return;
        }
        let Some(project) = self.computer_target().map(str::to_owned) else {
            return;
        };
        let Some((broker, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        let scope = CloudProject::new(broker, binding, project, Default::default());
        self.computer_page.scope = Some(scope.clone());
        self.computer_page.task = Some(cx.spawn(async move |this, cx| {
            let worker = scope.clone();
            let fetched = cx.background_spawn(async move { worker.settings() }).await;
            let _ = this.update(cx, |s, cx| {
                if !s.computer_active(&scope, cx) {
                    return;
                }
                match fetched {
                    Ok(settings) => s.computer_page.loaded = Some(settings),
                    Err(err) => s.computer_page.error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn save_cloud_computer(
        &mut self,
        key: SavingKey,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.computer_page.scope.clone() else {
            return;
        };
        if self.computer_page.saving.is_some() || !self.computer_active(&scope, cx) {
            return;
        }
        let Some(project) = self.computer_target().map(str::to_owned) else {
            return;
        };
        let Some(loaded) = self.computer_page.loaded.clone() else {
            return;
        };
        self.computer_page.saving = Some(key);
        self.computer_page.error = None;
        cx.notify();
        self.computer_page.task = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { loaded.update(key, value) }).await;
            let _ = this.update(cx, |s, cx| {
                if !s.computer_active(&scope, cx) {
                    return;
                }
                s.computer_page.saving = None;
                match result {
                    Ok(updated) => {
                        let sandbox = updated.value().clone();
                        s.computer_page.loaded = Some(updated);
                        cx.emit(SettingsEvent::CloudSandboxChanged { project, sandbox });
                    }
                    Err(err) => {
                        s.computer_page.error = Some(err);
                        if value && key == SavingKey::Stream && s.computer_target().is_some() {
                            s.review_computer_billing(err, project, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn review_computer_billing(
        &mut self,
        error: SandboxError,
        project: String,
        cx: &mut Context<Self>,
    ) {
        use crate::features::settings::BillingIntent;
        let intent = match error {
            SandboxError::HoursExhausted => BillingIntent::Hours(project),
            SandboxError::PlanRequired => BillingIntent::Screen {
                target: po_client::application::computers::ConnectionTarget::Cloud(project),
                name: if self.page == Page::OtherComputers {
                    Some(self.cloud_details.name.read(cx).text().to_owned())
                } else {
                    self.computer_page.label.clone()
                }
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned()),
            },
            _ => return,
        };
        self.open_billing(intent, None, cx);
    }

    pub(super) fn cloud_computer(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let sandbox = self.computer_page.loaded.as_ref().map(ComputerSettings::value);
        let show_screen = crate::features::flags::cloud_screen_enabled(&self.preferences, cx);
        let show_isolated_agents =
            crate::features::flags::isolated_agent_sandboxes_enabled(&self.preferences, cx);
        let stream_on = sandbox.is_none_or(CloudSandbox::stream_enabled);
        let isolated_agents_on =
            sandbox.is_some_and(CloudSandbox::isolated_agent_sandboxes_enabled);
        let plan_locked = sandbox.is_some_and(|s| s.desktop_entitled == Some(false));
        let disabled = sandbox.is_none() || self.computer_page.saving.is_some();

        let meta = theme::ty().ui.meta;
        let stream_help = tr(if plan_locked {
            "cloud.settings.computer.planRequired"
        } else {
            "cloud.settings.computer.streamHelp"
        });
        let isolated_agents_help = tr("cloud.settings.computer.isolatedAgentsHelp");

        let card = |id: &'static str,
                    key: SavingKey,
                    on: bool,
                    title: &'static str,
                    help: &'static str,
                    cx: &mut Context<Self>| {
            let border = if on { t.accent } else { t.border_subtle };
            let bg = if on {
                theme::fade(t.accent, 0.08)
            } else {
                theme::fade(t.accent, 0.)
            };
            v_flex()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex_1()
                .min_w_0()
                .p(px(14.))
                .gap(px(6.))
                .rounded(px(metric::CONTROL_RADIUS + 2.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .when(!disabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(|s| {
                            s.bg(if on {
                                theme::fade(t.accent, 0.13)
                            } else {
                                t.hover
                            })
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.save_cloud_computer(key, !on, cx);
                        }))
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(theme::ty().ui.label))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if disabled { t.text_disabled } else { t.text })
                                .child(title),
                        )
                        .child(
                            div()
                                .size(px(18.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(if on { t.accent } else { t.border_subtle })
                                .bg(if on {
                                    theme::fade(t.accent, 0.18)
                                } else {
                                    theme::fade(t.accent, 0.)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(on, |d| {
                                    d.child(
                                        Icon::new("check")
                                            .with_size(px(12.))
                                            .stroke(2.)
                                            .color(t.accent),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(meta))
                        .line_height(relative(1.45))
                        .text_color(t.subtle)
                        .child(help),
                )
        };

        let mut section = SettingsSection::new(tr(Page::CloudComputer.title())).child(
            div()
                .pb(px(12.))
                .text_size(px(meta))
                .line_height(relative(1.45))
                .text_color(t.subtle)
                .child(tr("cloud.settings.computer.detail")),
        );
        if let Some(error) = self.computer_page.error {
            let msg = match error {
                SandboxError::PlanRequired => tr("cloud.settings.computer.planRequired"),
                SandboxError::HoursExhausted => tr("cloud.message.workspace-hours-exhausted"),
                SandboxError::Busy => tr("cloud.settings.computer.workbenchBusy"),
                SandboxError::Failed => tr("cloud.settings.computer.failed"),
            };
            section = section.child(div().pb(px(10.)).child(MutedRow::new(msg).danger()));
            if matches!(
                error,
                SandboxError::PlanRequired | SandboxError::HoursExhausted
            ) && crate::features::flags::payments_enabled(&self.preferences, cx)
                && let Some(project) = self.cloud_project.clone()
            {
                section = section.child(
                    crate::ui::components::Button::new("computer-billing")
                        .label(tr("native.billing.reviewPlanAction"))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.review_computer_billing(error, project.clone(), cx);
                        })),
                );
            }
        }
        let mut rows = v_flex().w_full().gap(px(12.));
        if show_screen {
            rows = rows.child(h_flex().w_full().items_stretch().gap(px(12.)).child(card(
                "cloud-computer-stream-toggle",
                SavingKey::Stream,
                stream_on,
                tr("cloud.settings.computer.stream"),
                stream_help,
                cx,
            )));
        }
        if show_isolated_agents {
            rows = rows.child(h_flex().w_full().items_stretch().gap(px(12.)).child(card(
                "cloud-computer-isolated-agents-toggle",
                SavingKey::IsolatedAgents,
                isolated_agents_on,
                tr("cloud.settings.computer.isolatedAgents"),
                isolated_agents_help,
                cx,
            )));
        }
        if let Some(identity) = self.computer_page.identity.as_ref() {
            let computer_key = self.cloud_project.as_deref().unwrap_or("cloud");
            let label = self
                .computer_page
                .label
                .clone()
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
            rows =
                rows.child(self.cloud_computer_banner_card(computer_key, label, identity, t, cx));
        }
        section.child(rows).into_any_element()
    }

    #[cfg(test)]
    pub fn cloud_computer_state(&self) -> Option<(bool, bool, bool, bool)> {
        let sandbox = self.computer_page.loaded.as_ref()?.value();
        Some((
            sandbox.desktop_enabled(),
            sandbox.stream_enabled(),
            sandbox.desktop_pending(),
            self.computer_page.error.is_some(),
        ))
    }
}
