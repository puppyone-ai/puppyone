//! Centered fallback loading surface rendered on the ADE main canvas only when
//! no authenticated Cloud Control Plane is available yet (or recovery is needed),
//! matching PuppyOne's canonical page loading mark (`ProjectPreparation`,
//! `EditorArea`, `FileMode`). Signed-in Cloud cards open via the chat control
//! plane without waiting for sandbox boot.
use super::{AgentBenchLauncher, machine_pool::ConnectionState};
use crate::theme::visuals;
use crate::{
    features::agent_bench::PendingCard,
    localization::{Arg, t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{Button, ButtonVariant},
        loading::{LoaderSize, LoadingMark, Tone},
    },
    workspace::machine::ConnectionTarget,
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

impl AgentBenchLauncher {
    /// Renders the pending-conversation view for `pending` when its Cloud
    /// Machine is still connecting or failed to connect.
    pub(super) fn render_pending_card(
        &self,
        launcher: Entity<Self>,
        pending: &PendingCard,
        cx: &App,
    ) -> Option<AnyElement> {
        let project_id = ConnectionTarget::cloud_project_from_tab_root(&pending.root)?.to_owned();
        let t = cx.palette();
        let state = self.pool.state(&project_id);
        let machine_label = self.resolve_cloud_machine_label(&project_id, cx);

        let body = match state {
            ConnectionState::Failed(reason) => {
                let retry_id = project_id.clone();
                let retry_launcher = launcher.clone();
                let detail = if reason.trim().is_empty() {
                    tr("cloud.agent.connectionError").to_owned()
                } else {
                    reason
                };
                v_flex()
                    .w_full()
                    .max_w(px(420.))
                    .px(px(visuals::spacing().wide))
                    .py(px(visuals::spacing().dialog))
                    .gap(px(visuals::spacing().section))
                    .items_center()
                    .rounded(px(visuals::corners().dialog))
                    .bg(theme::alpha(t.hover, 0.55))
                    .border_1()
                    .border_color(t.divider)
                    .child(
                        div()
                            .text_center()
                            .text_size(px(visuals::labels().body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.danger)
                            .child(detail),
                    )
                    .child(
                        h_flex().child(
                            Button::new("ade-pending-card-retry")
                                .debug_selector(|| "ade-pending-card-retry".into())
                                .variant(ButtonVariant::Outline)
                                .icon("rotate-ccw")
                                .label(tr("common.action.retry"))
                                .on_click(move |_, _, cx| {
                                    retry_launcher.update(cx, |l, cx| {
                                        l.request_cloud_retry(retry_id.clone(), cx);
                                    });
                                }),
                        ),
                    )
                    .into_any_element()
            }
            ConnectionState::Cold | ConnectionState::Connecting { .. } | ConnectionState::Live => {
                let status = tf(
                    "ade.switch.connectingMachine",
                    &[("machine", Arg::from(machine_label.as_str()))],
                );
                div()
                    .debug_selector(|| "ade-pending-card-loading".into())
                    .child(
                        LoadingMark::new("ade-pending-card-loading")
                            .area()
                            .size(LoaderSize::Md)
                            .tone(Tone::Neutral)
                            .label(status),
                    )
                    .into_any_element()
            }
        };

        Some(
            div()
                .id("ade-pending-card")
                .debug_selector(|| "ade-pending-card".into())
                .size_full()
                .bg(t.agent())
                .flex()
                .items_center()
                .justify_center()
                .p(px(visuals::spacing().outer))
                .child(body)
                .into_any_element(),
        )
    }

    fn resolve_cloud_machine_label(&self, project_id: &str, cx: &App) -> String {
        let catalog_name = self.cloud_catalog.as_ref().and_then(|cat| {
            let cat = cat.read(cx);
            match &cat.state {
                crate::features::cloud::CatalogState::Ready(entries) => entries
                    .iter()
                    .find(|e| e.id == project_id)
                    .map(|e| e.name.clone()),
                _ => None,
            }
        });
        if let Some(name) = catalog_name {
            return name;
        }
        let org_id = crate::features::cloud::owner_of(project_id, cx);
        let matched = crate::features::cloud::global_machines_read(cx).and_then(|machines| {
            org_id
                .as_deref()
                .and_then(|id| machines.machines().iter().find(|m| m.id == id))
                .or_else(|| machines.machines().iter().find(|m| m.is_default))
                .or_else(|| machines.machines().first())
        });
        if let Some(machine) = matched {
            return crate::features::cloud::machine_name(machine);
        }
        tr("cloud.home.location.cloud").to_owned()
    }
}
