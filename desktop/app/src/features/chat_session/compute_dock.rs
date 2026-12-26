//! Provider-scoped `ModelConnections` & `ManagedCompute` wallet dock rendered
//! inside [`UnifiedChatConversation`] whenever the active Provider declares
//! `Capability::ModelConnections` (i.e. PuppyOne's Built-in billed Provider,
//! orthogonal to Local / Remote / Cloud host).
use super::conversation::{UnifiedChatConversation, UnifiedChatEvent};
use super::domain::chat_policy::{ComputeSnapshot, ComputeView, ManagedCompute, derive_compute};
use super::domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use super::ui::elements::{ButtonTone, agent_button};
use super::ui::theme::AgentTheme;
use crate::agent::contract::dto::{Capability, Model, RuntimeInspection};
use crate::agent::contract::session_port::SessionCommand;
use crate::localization::t;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use po_client::cloud_access::model_connections::{
    ManagedComputeSnapshot, ModelConnectionSnapshot, catalog_revision,
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

/// Projects the app's live `ComputeWallet` entity into a chat snapshot.
fn managed_compute_of(
    wallet: &crate::features::model_connections::ComputeWallet,
) -> ManagedCompute {
    let reason = wallet.reason();
    ManagedCompute {
        signed_in: wallet.signed_in(),
        available: reason == crate::features::model_connections::ComputeReason::Ready,
        reason: reason.key(),
        error_code: wallet.error_code().map(|c| c.key()),
        trial_credit_micro_usd: wallet.trial_credit_micro_usd(),
        pending: wallet.pending,
        sign_in_failed: wallet.sign_in_failed,
    }
}

/// Direct projection from the `po-agent` authority snapshot.
fn managed_compute_of_snapshot(
    snap: &ManagedComputeSnapshot,
    sign_in_failed: bool,
) -> ManagedCompute {
    ManagedCompute {
        signed_in: snap.signed_in,
        available: snap.available,
        reason: snap.reason.key(),
        error_code: snap.error_code.map(|c| c.key()),
        trial_credit_micro_usd: snap.trial_credit_micro_usd,
        pending: snap.pending,
        sign_in_failed,
    }
}

/// Projects the unified `po-agent` snapshot into the Chat panel's display model
/// without blocking disk or network I/O.
pub(crate) fn project_compute_snapshot(
    snap: &ModelConnectionSnapshot,
    sign_in_failed: bool,
) -> ComputeSnapshot {
    let connections = snap.agent_connections();
    ComputeSnapshot {
        revision: catalog_revision(&connections),
        sources: snap.ready_sources(),
        managed: Some(managed_compute_of_snapshot(&snap.managed, sign_in_failed)),
    }
}

/// Reads the current snapshot from the app's unified store without blocking.
pub(crate) fn current_compute_snapshot(cx: &App, sign_in_failed: bool) -> Option<ComputeSnapshot> {
    crate::features::model_connections::snapshot(cx)
        .map(|snap| project_compute_snapshot(&snap, sign_in_failed))
}

/// Projects a [`RuntimeInspection`] for the L1 launcher's parameter controls:
/// for runtimes backed by `Capability::ModelConnections`, filters `models` to
/// the user's ready/allowed connections using the unified [`ComputeSnapshot`].
pub fn filter_launcher_inspection(
    inspection: &RuntimeInspection,
    payments: bool,
    selected_model: Option<&str>,
    cx: &App,
) -> RuntimeInspection {
    if !inspection.capability(Capability::ModelConnections) {
        return inspection.clone();
    }
    let snapshot = current_compute_snapshot(cx, false);
    let view = derive_compute(
        snapshot.as_ref(),
        &inspection.models,
        payments,
        selected_model,
        false,
    );
    let mut filtered = inspection.clone();
    filtered.models = view.offered;
    filtered
}

impl UnifiedChatConversation {
    /// Rereads saved custom connections in the unified authority; any resulting
    /// snapshot change notifies every open chat and invalidates `AgentEngine`.
    pub fn reload_model_connections(&mut self, cx: &mut Context<Self>) {
        if self.reports_agent_state() {
            crate::features::model_connections::reload_saved(cx);
        }
    }

    pub(in crate::features::chat_session) fn watch_local_model_connections(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let store = crate::features::model_connections::global_store(cx);
        cx.observe(&store, |s, _, cx| {
            let sign_in_failed = s.setup.wallet.as_ref().is_some_and(|w| w.sign_in_failed);
            if let Some(snapshot) = current_compute_snapshot(cx, sign_in_failed) {
                s.apply_compute(snapshot, cx);
            }
        })
        .detach();
        let sign_in_failed = self.setup.wallet.as_ref().is_some_and(|w| w.sign_in_failed);
        if let Some(snapshot) = current_compute_snapshot(cx, sign_in_failed) {
            self.apply_compute(snapshot, cx);
        }
        let needs_poll = self.setup.compute_poll.is_none();
        if needs_poll {
            let task = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(30))
                        .await;
                    let alive = this.update(cx, |s, cx| {
                        if s.setup.payments && s.setup.wallet.as_ref().is_some_and(|w| w.signed_in)
                        {
                            crate::features::model_connections::refresh_managed(false, cx);
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            });
            self.setup.compute_poll = Some(task);
        }
    }

    pub(in crate::features::chat_session) fn watch_local_wallet(&mut self, cx: &mut Context<Self>) {
        let wallet = crate::features::model_connections::global_compute(cx);
        cx.observe(&wallet, |s, wallet, cx| {
            let managed = managed_compute_of(wallet.read(cx));
            if let Some(compute) = s.setup.compute.as_mut() {
                compute.managed = Some(managed.clone());
            }
            s.setup.wallet = Some(managed);
            s.refresh_views();
            cx.notify();
        })
        .detach();
        self.setup.wallet = Some(managed_compute_of(wallet.read(cx)));
        wallet.update(cx, |w, cx| w.refresh(false, cx));
    }

    pub(in crate::features::chat_session) fn apply_compute(
        &mut self,
        mut snapshot: ComputeSnapshot,
        cx: &mut Context<Self>,
    ) {
        if !self.reports_agent_state() {
            return;
        }
        let (wallet, prev_revision) = (
            self.setup.wallet.clone(),
            self.setup.compute_revision.clone(),
        );
        if snapshot.managed.is_none() {
            snapshot.managed = wallet;
        }
        let revision = Some(snapshot.revision.clone());
        let changed = prev_revision.is_some() && prev_revision != revision;
        let missing_models = prev_revision.is_none()
            && !snapshot.sources.is_empty()
            && self.agent_state().is_some_and(|state| {
                state.initialized && self.runtime_view(&state).runtime_models.is_empty()
            });
        if changed || missing_models {
            self.send_command(SessionCommand::RefreshModelConnections);
        }
        self.setup.compute_revision = revision;
        self.setup.compute = Some(snapshot);
        self.refresh_views();
        cx.notify();
    }

    pub(in crate::features::chat_session) fn compute_view(
        &self,
        models: &[Model],
        selected: Option<&str>,
    ) -> ComputeView {
        let setup = &self.setup;
        derive_compute(
            setup.compute.as_ref(),
            models,
            setup.payments,
            selected,
            setup.compute_access_prompt,
        )
    }

    pub(in crate::features::chat_session) fn credit_gate(
        &self,
        available: String,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::features::billing_ui::*;
        use crate::ui::components::ButtonVariant;
        use gpui_kit::base::Disableable as _;
        let palette = cx.palette();
        let title = t("agent.compute.insufficientCredit");
        v_flex()
            .id("ai-credit-gate")
            .role(Role::Alert)
            .w_full()
            .min_w_0()
            .gap(px(8.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.panel_raised)
            .shadow_sm()
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(Icon::new("wallet").with_size(px(16.)).color(palette.info))
                    .child(
                        text(title, 13., 20., palette.text)
                            .debug_selector(move || format!("agent-compute-title:{title}"))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(text(
                crate::localization::tf("native.billing.gate", &[("amount", available.into())]),
                13.,
                20.,
                palette.muted,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        action(
                            "agent-compute-own",
                            t("agent.compute.customize"),
                            ButtonVariant::Ghost,
                        )
                        .h(px(28.))
                        .disabled(disabled)
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(UnifiedChatEvent::OpenModelConnections)
                        })),
                    )
                    .child(
                        action(
                            "agent-compute-balance",
                            t("native.billing.topUp"),
                            ButtonVariant::Solid,
                        )
                        .h(px(28.))
                        .disabled(disabled)
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.emit(UnifiedChatEvent::OpenAccount)),
                        ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::features::chat_session) fn render_compute(
        &self,
        compute: &ComputeView,
        selected: Option<&str>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut section = v_flex().gap(px(8.));
        if !(compute.setup_prompt || compute.paid_prompt) {
            let icon = if compute.own_compute_only {
                "server"
            } else {
                match compute.source {
                    "managed" => "sparkles",
                    "api" => "key-round",
                    _ => "server",
                }
            };
            let label = if compute.own_compute_only {
                t("agent.compute.customize")
            } else {
                t(match compute.source {
                    "managed" => "agent.compute.managed",
                    "api" => "agent.compute.source.api",
                    _ => "agent.compute.source.local",
                })
            };
            let selector = format!("agent-compute-summary:{label}");
            let mut summary = h_flex()
                .debug_selector(move || selector)
                .gap(px(6.))
                .min_w_0()
                .text_size(px(m.left.content))
                .text_color(a.text_subtle)
                .child(
                    Icon::new(icon)
                        .with_size(px(14.))
                        .stroke(1.7)
                        .color(a.text_subtle),
                )
                .child(div().flex_shrink_0().child(label));
            if compute.show_picker {
                let compute_snap = self.setup.compute.as_ref();
                let control = AgentSessionControl {
                    id: AgentSessionControlId::Model,
                    value: compute
                        .ready
                        .then(|| selected.map(str::to_string))
                        .flatten(),
                    options: compute
                        .offered
                        .iter()
                        .map(|model| {
                            let managed = compute_snap.and_then(|s| {
                                s.sources
                                    .get(model.connection_id.as_deref().unwrap_or_default())
                            }) == Some(&"managed");
                            AgentSessionControlOption {
                                value: model.model.clone(),
                                label: if managed {
                                    t("agent.compute.managed").to_string()
                                } else {
                                    model.display_name.clone()
                                },
                                description: (!managed).then(|| model.description.clone()),
                                keywords: (!managed)
                                    .then(|| format!("{} {}", model.id, model.model)),
                                provider: None,
                                efforts: Vec::new(),
                                default_effort: None,
                            }
                        })
                        .collect(),
                };
                let picker = self
                    .pickers
                    .update(cx, |p, cx| p.picker(&control, 220., disabled, cx));
                summary = summary.child(picker);
            }
            section = section.child(summary);
        }
        let prompt = |title: SharedString, detail: Option<SharedString>| {
            let selector = format!("agent-compute-title:{title}");
            v_flex()
                .gap(px(4.))
                .child(
                    div()
                        .debug_selector(move || selector)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(a.text)
                        .child(title),
                )
                .children(detail.map(|detail| {
                    let selector = format!("agent-compute-detail:{detail}");
                    div()
                        .debug_selector(move || selector)
                        .whitespace_normal()
                        .text_color(a.text_muted)
                        .child(detail)
                }))
        };
        let frame = || {
            v_flex()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(a.blocking_border)
                .bg(a.blocking_surface)
                .text_size(px(m.left.content))
        };
        if compute.setup_prompt {
            section = section.child(
                frame()
                    .child(prompt(
                        t("agent.compute.title").into(),
                        Some(t("agent.compute.setupDetail").into()),
                    ))
                    .child(
                        h_flex().child(
                            agent_button(
                                "agent-compute-customize",
                                t("agent.compute.customize").into(),
                                ButtonTone::Primary,
                                disabled,
                                &a,
                            )
                            .debug_selector(|| "agent-compute-customize".into())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(UnifiedChatEvent::OpenModelConnections)
                            })),
                        ),
                    ),
            );
        }
        if compute.paid_prompt {
            let managed = compute.managed.clone();
            let signed_in = managed.as_ref().is_some_and(|m| m.signed_in);
            if signed_in
                && !compute.connecting
                && managed
                    .as_ref()
                    .is_some_and(|m| m.reason == "insufficient-credit")
            {
                use crate::features::model_connections::{global_compute, money};
                let wallet = global_compute(cx);
                let wallet = wallet.read(cx);
                let available = wallet
                    .balance
                    .filter(|_| wallet.matches_account(cx))
                    .map(|b| money(b.available_micro_usd))
                    .unwrap_or_else(|| "—".into());
                return section
                    .child(self.credit_gate(available, disabled, cx))
                    .into_any_element();
            }
            let title = if compute.connecting || !signed_in {
                t("agent.compute.accessTitle")
            } else {
                t("agent.compute.connectionUnavailable")
            };
            let trial = managed.as_ref().map_or(0, |m| m.trial_credit_micro_usd);
            let detail = (!signed_in).then(|| {
                if trial > 0 {
                    crate::localization::tf(
                        "agent.compute.trialOffer",
                        &[(
                            "amount",
                            crate::features::model_connections::money(trial).into(),
                        )],
                    )
                    .into()
                } else {
                    t("agent.compute.walletDetail").into()
                }
            });
            let pending = managed.as_ref().is_some_and(|m| m.pending);
            let action = if compute.connecting {
                agent_button(
                    "agent-compute-connecting",
                    t("agent.compute.connecting").into(),
                    ButtonTone::Primary,
                    true,
                    &a,
                )
                .debug_selector(|| "agent-compute-connecting".into())
            } else if !signed_in {
                agent_button(
                    "agent-compute-sign-in",
                    t("agent.compute.signInToStart").into(),
                    ButtonTone::Primary,
                    disabled || pending,
                    &a,
                )
                .debug_selector(|| "agent-compute-sign-in".into())
                .on_click(cx.listener(|_, _, _, cx| {
                    if crate::features::flags::account_available(cx) {
                        cx.emit(UnifiedChatEvent::OpenAccount);
                    } else {
                        crate::features::model_connections::global_compute(cx)
                            .update(cx, |w, cx| w.sign_in(cx));
                    }
                }))
            } else {
                agent_button(
                    "agent-compute-retry",
                    t("common.action.retry").into(),
                    ButtonTone::Primary,
                    pending,
                    &a,
                )
                .debug_selector(|| "agent-compute-retry".into())
                .on_click(cx.listener(|_, _, _, cx| {
                    crate::features::model_connections::global_compute(cx)
                        .update(cx, |w, cx| w.refresh(true, cx))
                }))
            };
            let mut actions = h_flex().gap(px(6.)).child(action);
            if !signed_in {
                actions = actions.child(
                    agent_button(
                        "agent-compute-own",
                        t("agent.compute.customize").into(),
                        ButtonTone::Quiet,
                        disabled,
                        &a,
                    )
                    .debug_selector(|| "agent-compute-own".into())
                    .on_click(
                        cx.listener(|_, _, _, cx| cx.emit(UnifiedChatEvent::OpenModelConnections)),
                    ),
                );
            }
            let alert = (!compute.connecting
                && managed.as_ref().is_some_and(|m| {
                    m.sign_in_failed && (!m.signed_in || m.reason != "gateway-unavailable")
                }))
            .then(|| {
                div()
                    .id("agent-compute-alert")
                    .role(Role::Alert)
                    .aria_label(t("agent.compute.signInUnavailable"))
                    .test_support()
                    .debug_selector(|| "agent-compute-alert".into())
                    .text_color(a.text_muted)
                    .child(t("agent.compute.signInUnavailable"))
            });
            section = section.child(
                frame()
                    .child(prompt(title.into(), detail))
                    .child(actions)
                    .children(alert),
            );
        }
        section.into_any_element()
    }
}
