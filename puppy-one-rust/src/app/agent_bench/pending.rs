//! Quiet conversation skeleton rendered on the ADE main canvas while a clicked
//! Cloud conversation's Machine is still connecting (`Cold` / `Connecting`) or
//! needs recovery (`Failed`), so opening a historical conversation never flashes
//! an empty "New chat" launcher.
use super::{AgentBenchLauncher, machine_pool::ConnectionState};
use crate::{
    features::agent_bench::PendingCard,
    localization::{Arg, t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{Button, ButtonVariant, Icon, MachineMarkSize, ProductIcon},
        loading::LoadingMark,
    },
    workspace::machine::MachineId,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

impl AgentBenchLauncher {
    /// Renders the pending-conversation view for `pending` when its Cloud
    /// Machine is still connecting or failed to connect.
    pub(super) fn render_pending_card(
        &self,
        launcher: Entity<Self>,
        pending: &PendingCard,
        cx: &App,
    ) -> Option<AnyElement> {
        let project_id = MachineId::cloud_project_from_tab_root(&pending.root)?.to_owned();
        let t = cx.palette();
        let state = self.pool.state(&project_id);
        let title = if pending.title.trim().is_empty() {
            tr("puppytwo.sidebar.newChat").to_owned()
        } else {
            pending.title.clone()
        };
        let (machine_label, machine_mark) = self.resolve_cloud_machine_badge(&project_id, cx);
        let shimmer = theme::alpha(t.hover, if t.dark { 0.72 } else { 0.92 });
        let shimmer_soft = theme::alpha(t.hover, if t.dark { 0.48 } else { 0.65 });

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
                    .max_w(px(540.))
                    .px(px(20.))
                    .py(px(18.))
                    .gap(px(10.))
                    .rounded(px(12.))
                    .bg(theme::alpha(t.hover, 0.55))
                    .border_1()
                    .border_color(t.divider)
                    .child(
                        div()
                            .text_size(px(13.))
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
                v_flex()
                    .w_full()
                    .max_w(px(640.))
                    .gap(px(18.))
                    // Quiet user prompt bubble skeleton (right-aligned)
                    .child(
                        h_flex().w_full().justify_end().child(
                            div()
                                .w(px(220.))
                                .h(px(34.))
                                .rounded(px(12.))
                                .bg(shimmer),
                        ),
                    )
                    // Quiet assistant transcript skeleton (left-aligned lines)
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(9.))
                            .child(div().w(px(420.)).max_w_full().h(px(13.)).rounded(px(6.)).bg(shimmer))
                            .child(div().w(px(340.)).max_w_full().h(px(13.)).rounded(px(6.)).bg(shimmer_soft))
                            .child(div().w(px(260.)).max_w_full().h(px(13.)).rounded(px(6.)).bg(shimmer_soft)),
                    )
                    .child(
                        h_flex()
                            .pt(px(6.))
                            .gap(px(8.))
                            .items_center()
                            .text_size(px(12.5))
                            .text_color(t.muted)
                            .child(LoadingMark::new("ade-pending-card-loading").beside(status.clone()))
                            .child(status),
                    )
                    .into_any_element()
            }
        };

        Some(
            v_flex()
                .id("ade-pending-card")
                .debug_selector(|| "ade-pending-card".into())
                .size_full()
                .bg(t.agent())
                .px(px(28.))
                .py(px(24.))
                .items_center()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(640.))
                        .flex_1()
                        .gap(px(22.))
                        .child(
                            v_flex()
                                .gap(px(8.))
                                .pb(px(14.))
                                .border_b_1()
                                .border_color(t.divider)
                                .child(
                                    h_flex()
                                        .gap(px(6.))
                                        .items_center()
                                        .text_size(px(12.))
                                        .text_color(t.muted)
                                        .child(machine_mark)
                                        .child(machine_label),
                                )
                                .child(
                                    div()
                                        .id("ade-pending-card-title")
                                        .debug_selector(|| "ade-pending-card-title".into())
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .truncate()
                                        .child(title),
                                ),
                        )
                        .child(body),
                )
                .into_any_element(),
        )
    }

    fn resolve_cloud_machine_badge(&self, project_id: &str, cx: &App) -> (String, AnyElement) {
        let t = cx.palette();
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
        let org_id = crate::features::cloud::owner_of(project_id, cx);
        let matched = crate::features::cloud::global_machines_read(cx).and_then(|machines| {
            org_id
                .as_deref()
                .and_then(|id| machines.machines().iter().find(|m| m.id == id))
                .or_else(|| machines.machines().iter().find(|m| m.is_default))
                .or_else(|| machines.machines().first())
        });
        if let Some(machine) = matched {
            let label = catalog_name.unwrap_or_else(|| crate::features::cloud::machine_name(machine));
            let mark = crate::features::cloud::machine_mark(machine)
                .size(MachineMarkSize::Small)
                .into_any_element();
            return (label, mark);
        }
        (
            catalog_name.unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned()),
            Icon::product(ProductIcon::Cloud)
                .with_size(px(14.))
                .stroke(1.6)
                .color(t.muted)
                .into_any_element(),
        )
    }
}
