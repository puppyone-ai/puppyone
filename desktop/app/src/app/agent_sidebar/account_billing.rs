//! P15. The account's balance and this computer's space are different scopes.
use super::*;
use crate::features::{billing_ui::*, cloud, model_connections as models};
use crate::ui::components::ButtonVariant;

struct SpaceBilling {
    org: String,
    label: String,
    rows: Vec<(&'static str, String, f64, f64)>,
}

pub(super) struct Readings {
    namespace: String,
    org: Option<String>,
    wallet: Entity<models::ComputeWallet>,
    _subscription: Subscription,
    snapshot: Option<cloud::PlanSnapshot>,
}
impl AgentSidebar {
    fn billing_space(&self, cx: &App) -> Option<String> {
        match self.sessions.read(cx).active_machine() {
            Machine::Cloud(id) => cloud::owner_of(&id, cx),
            _ => cloud::global_machines_read(cx)?
                .machines()
                .iter()
                .find(|m| m.is_default)
                .map(|m| m.id.clone()),
        }
    }
    pub(super) fn load_account_billing(&mut self, cx: &mut Context<Self>) {
        self.account_billing = None;
        if !crate::features::flags::payments_enabled(&self.preferences, cx) {
            return;
        }
        let Some((_, binding)) = cloud::account::broker_and_binding(cx) else {
            return;
        };
        let ns = cloud::billing_namespace(&binding);
        let org = self.billing_space(cx);
        let wallet = models::global_compute(cx);
        wallet.update(cx, |w, cx| w.refresh(false, cx));
        let subscription = cx.observe(&wallet, |s, _, cx| {
            if s.account_menu_open {
                cx.notify();
            }
        });
        self.account_billing = Some(Readings {
            namespace: ns.clone(),
            org: org.clone(),
            wallet,
            _subscription: subscription,
            snapshot: None,
        });
        let (Some(org), Some(client)) = (org, cloud::billing_client(cx)) else {
            return;
        };
        let cached = cloud::cached_billing(&ns, &org, cx);
        let read = cached.clone();
        let id = org.clone();
        let task =
            cx.background_spawn(async move { cloud::fetch_billing(&client, &id, &read, false) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |s, cx| {
                if !s.account_menu_open
                    || s.billing_space(cx).as_ref() != Some(&org)
                    || !cloud::account::broker_and_binding(cx)
                        .is_some_and(|(_, b)| cloud::billing_namespace(&b) == ns)
                {
                    return;
                }
                if let Some(readings) = s
                    .account_billing
                    .as_mut()
                    .filter(|r| r.namespace == ns && r.org.as_ref() == Some(&org))
                {
                    readings.snapshot = Some(cloud::settle_billing(&ns, &org, cached, loaded, cx));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn account_billing_view(&self, t: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        #[cfg(feature = "dev-capture")]
        if crate::lab::billing_frame("account") {
            let rows = vec![
                (
                    "native.plan.computerHours",
                    "93 / 300 h".to_owned(),
                    93.,
                    300.,
                ),
                (
                    "settings.plan.storageLabel",
                    "8 / 60 GB".to_owned(),
                    8.,
                    60.,
                ),
            ];
            return Some(self.billing_body(
                "$0.84".into(),
                Some(SpaceBilling {
                    org: "o1".to_owned(),
                    label: "Acme Research · Team".to_owned(),
                    rows,
                }),
                *t,
                cx,
            ));
        }
        let r = self.account_billing.as_ref()?;
        let (_, binding) = cloud::account::broker_and_binding(cx)?;
        if r.namespace != cloud::billing_namespace(&binding)
            || !crate::features::flags::payments_enabled(&self.preferences, cx)
        {
            return None;
        }
        let t = *t;
        let wallet = r.wallet.read(cx);
        let balance = wallet
            .balance
            .filter(|_| wallet.matches_account(cx))
            .map(|b| models::money(b.available_micro_usd))
            .unwrap_or_else(|| "—".into());
        let space = (|| {
            let org = r
                .org
                .clone()
                .filter(|id| self.billing_space(cx).as_ref() == Some(id))?;
            let snapshot = r
                .snapshot
                .as_ref()
                .filter(|r| !r.error && r.can_manage_billing == Some(true))?;
            let machine = cloud::global_machines_read(cx)?
                .machines()
                .iter()
                .find(|m| m.id == org)?;
            let holding = crate::workspace::cloud::pricing::resolve_holding(
                snapshot.summary.as_ref(),
                snapshot.catalog.as_ref(),
            );
            let label = format!(
                "{} · {}",
                cloud::machine_name(machine),
                tr(&format!("native.plan.name.{}", holding.plan()?.key()))
            );
            Some(SpaceBilling {
                org,
                label,
                rows: crate::features::settings::usage_summary(snapshot),
            })
        })();
        Some(self.billing_body(balance, space, t, cx))
    }
    fn billing_body(
        &self,
        balance: String,
        space: Option<SpaceBilling>,
        t: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let spacing = theme::visuals::spacing();
        let credit = h_flex()
            .gap(px(spacing.normal))
            .child(text(balance, 13., 20., t.text))
            .child(
                action(
                    "ade-account-topup",
                    tr("native.billing.topUp"),
                    ButtonVariant::Secondary,
                )
                .h(px(spacing.deep))
                .px(px(spacing.content))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.account_menu_open = false;
                    cx.emit(AgentSidebarEvent::TopUp);
                    cx.notify();
                })),
            );
        let mut body = v_flex()
            .w_full()
            .px(px(spacing.normal))
            .gap(px(spacing.content))
            .child(row(tr("agent.compute.availableBalance"), credit, t));
        if let Some(SpaceBilling { org, label, rows }) = space {
            body = body.child(fine(label, t).truncate());
            for (key, amount, used, total) in rows {
                let storage = key == "settings.plan.storageLabel";
                body = body.child(
                    v_flex()
                        .gap(px(spacing.tight))
                        .child(
                            h_flex()
                                .justify_between()
                                .child(text(tr(key), 13., 20., t.text))
                                .child(fine(amount, t).font_family(theme::mono())),
                        )
                        .child(meter(used, total, true, t)),
                );
                if storage && used >= total && total > 0. {
                    let space = org.clone();
                    body = body.child(
                        action(
                            "ade-storage-full",
                            tr("native.billing.storageFull"),
                            ButtonVariant::Secondary,
                        )
                        .w_full()
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.billing_space(cx).as_ref() == Some(&space) {
                                s.account_menu_open = false;
                                cx.emit(AgentSidebarEvent::StorageFull(space.clone()));
                                cx.notify();
                            }
                        })),
                    );
                } else if total > 0. && used >= total * 0.8 {
                    let urgent = used >= total * 0.95;
                    body = body.child(text(
                        tr(match (storage, used >= total) {
                            (true, _) => "native.billing.storageLow",
                            (false, true) => "native.billing.out",
                            _ => "native.billing.hoursLow",
                        }),
                        12.,
                        18.,
                        if urgent { t.danger } else { t.warning },
                    ));
                }
            }
            body = body.child(
                action(
                    "ade-account-plan",
                    tr("native.billing.manage"),
                    ButtonVariant::Ghost,
                )
                .w_full()
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.account_menu_open = false;
                    cx.emit(AgentSidebarEvent::ManagePlan(org.clone()));
                    cx.notify();
                })),
            );
        }
        body.into_any_element()
    }
}
