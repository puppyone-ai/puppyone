//! One footer trigger. The current organization owns the plan; the account owns AI credit.
use super::*;
use crate::features::{billing_ui::*, cloud, model_connections as models};
use crate::ui::components::ButtonVariant;

const ORGANIZATION_MENU_WIDTH: f32 = 320.;

pub(super) struct Readings {
    namespace: String,
    org: Option<String>,
    wallet: Entity<models::ComputeWallet>,
    _subscription: Subscription,
    snapshot: Option<cloud::PlanSnapshot>,
}
impl AgentSidebar {
    fn billing_space(&self, cx: &App) -> Option<String> {
        cloud::active_organization(cx).map(|org| org.id.clone())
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
    fn account_readings(&self, cx: &App) -> Option<&Readings> {
        let readings = self.account_billing.as_ref()?;
        let (_, binding) = cloud::account::broker_and_binding(cx)?;
        (readings.namespace == cloud::billing_namespace(&binding)
            && crate::features::flags::payments_enabled(&self.preferences, cx))
        .then_some(readings)
    }

    fn personal_credit(&self, t: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let wallet = self.account_readings(cx)?.wallet.read(cx);
        let amount = wallet
            .balance
            .filter(|_| wallet.matches_account(cx))
            .map(|b| models::money(b.available_micro_usd))
            .unwrap_or_else(|| "—".into());
        let sp = visuals::spacing();
        Some(
            h_flex()
                .w_full()
                .px(px(metric::MENU_ITEM_PADDING_INLINE))
                .py(px(sp.tight))
                .gap(px(sp.inline))
                .text_size(px(theme::ty().left.content))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(t.muted)
                        .child(tr("native.billing.personal")),
                )
                .child(div().text_color(t.text).child(amount))
                .child(
                    secondary("ade-account-topup", "native.billing.topUp").on_click(cx.listener(
                        |s, _, _, cx| {
                            if s.account_readings(cx).is_some() {
                                s.close_account_menu();
                                cx.emit(AgentSidebarEvent::TopUp);
                                cx.notify();
                            }
                        },
                    )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn close_account_menu(&mut self) {
        self.account_menu_open = false;
        self.account_details = false;
        self.account_billing = None;
    }

    fn organization_header(&self, t: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        use crate::features::settings::usage_summary;
        use crate::workspace::cloud::machines::PlanKey;
        let active = cloud::active_organization(cx);
        #[cfg(feature = "dev-capture")]
        let fixture = crate::lab::billing_frame("account").then(|| {
            crate::workspace::cloud::machines::OrganizationMembership {
                id: "o1".into(),
                name: "Acme Research".into(),
                ..Default::default()
            }
        });
        #[cfg(feature = "dev-capture")]
        let active = fixture.as_ref().or(active);
        let org = active?;
        let snapshot = self
            .account_readings(cx)
            .filter(|r| r.org.as_deref() == Some(&org.id))
            .and_then(|r| r.snapshot.as_ref());
        #[cfg(feature = "dev-capture")]
        let sample = fixture.as_ref().map(|_| account_fixture());
        #[cfg(feature = "dev-capture")]
        let snapshot = sample.as_ref().or(snapshot);
        let plan = snapshot.and_then(|s| usage_summary(s, &org.id));
        let detail = plan.as_ref().map(|p| p.detail.clone()).or_else(|| {
            org.plan_id
                .as_deref()
                .map(|id| tr(&format!("native.plan.name.{}", PlanKey::of(id).key())).to_owned())
        });
        let show_plan = snapshot.is_some_and(|s| {
            s.can_manage_billing == Some(true) && s.organization.as_deref() == Some(&org.id)
        });
        let ty = theme::ty();
        let sp = visuals::spacing();
        // Keep the prototype's columns stable across system fonts. At larger
        // sizes or for longer translations, let the actions wrap as a pair.
        let columns = match crate::localization::current_id().code() {
            "en" if ty.ui.hint <= 13. => Some((4., 3.)),
            "zh-Hans" => Some((1., 1.)),
            _ => None,
        };
        let button = |id, key, icon: &'static str, plan: bool| {
            let target = org.id.clone();
            let authority = cloud::current_memberships(cx)
                .and_then(|m| m.authority())
                .map(str::to_owned);
            action(id, tr(key), ButtonVariant::Outline)
                .min_w_0()
                .leading(
                    Icon::new(icon)
                        .with_size(px(sp.group))
                        .color(t.sidebar_text),
                )
                .flex_grow(1.)
                .when_some(columns, |b, (settings, billing)| {
                    b.flex_basis(px(0.))
                        .flex_grow(if plan { billing } else { settings })
                })
                .max_w_full()
                .h(px(theme::control() - sp.micro))
                .text_size(px(ty.ui.hint))
                .line_height(px(ty.left.line_height))
                .text_color(theme::mix(t.text, t.muted, 0.58))
                .font_weight(FontWeight::NORMAL)
                .border_color(t.border_strong)
                .px(px(sp.compact))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if authority.is_none()
                        || cloud::current_memberships(cx).and_then(|m| m.authority())
                            != authority.as_deref()
                        || !cloud::active_organization(cx).is_some_and(|m| m.id == target)
                    {
                        return;
                    }
                    let action = if plan {
                        AgentSidebarEvent::ManagePlan(target.clone())
                    } else {
                        AgentSidebarEvent::OpenSettings(Page::SpaceSettings)
                    };
                    s.close_account_menu();
                    cx.emit(action);
                    cx.notify();
                }))
        };
        let actions = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .mt(px(sp.block))
            .gap(px(sp.inline))
            .child(button(
                "ade-organization-settings",
                "native.organization.settings",
                "settings",
                false,
            ))
            .when(show_plan, |d| {
                d.child(button(
                    "ade-account-plan",
                    "native.organization.billing",
                    "credit-card",
                    true,
                ))
            });
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .px(px(sp.content))
                .py(px(sp.normal))
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(px(sp.micro))
                        .child(
                            div()
                                .text_size(px(ty.ui.label))
                                .line_height(px(ty.left.line_height + sp.micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .truncate()
                                .child(cloud::machine_name(org)),
                        )
                        .children(detail.map(|line| {
                            div()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.left.line_height))
                                .text_color(t.muted)
                                .child(line)
                        })),
                )
                .child(actions)
                .children(
                    plan.and_then(|p| p.hours)
                        .map(|h| h.view("ade-hours-meter", true, t).mt(px(sp.group))),
                )
                .into_any_element(),
        )
    }

    pub(super) fn organization_menu(
        &self,
        email: String,
        t: Theme,
        cx: &Context<Self>,
    ) -> impl FnOnce(Menu, &mut Window, &mut App) -> Menu + 'static {
        let details = self.account_details;
        let switch_page = {
            let host = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = host.update(cx, |s, cx| {
                    s.account_details = !details;
                    cx.notify();
                });
            }
        };
        let navigate = |page| {
            let host = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = host.update(cx, |s, cx| {
                    s.close_account_menu();
                    cx.emit(AgentSidebarEvent::OpenSettings(page));
                    cx.notify();
                });
            }
        };
        let account = navigate(Page::Account);
        let general = navigate(Page::General);
        let header = (!details)
            .then(|| self.organization_header(t, cx))
            .flatten();
        let wallet = details.then(|| self.personal_credit(t, cx)).flatten();
        let host = cx.weak_entity();
        let organizations = user_account::organization_items(cx, false, move |_, cx| {
            let _ = host.update(cx, |s, cx| {
                s.close_account_menu();
                cx.emit(AgentSidebarEvent::CreateOrganization);
                cx.notify();
            });
        });
        move |menu, window, _| {
            let sp = visuals::spacing();
            let width =
                px(ORGANIZATION_MENU_WIDTH).min(window.viewport_size().width - px(sp.panel));
            let menu = menu
                .variant(MenuVariant::Project)
                .fill(t.overlay)
                .palette(Theme {
                    shell_divider: t.border_strong,
                    ..t
                })
                .w(width)
                .max_w(width);
            if details {
                let back = MenuItem::new(tr("ade.files.back"))
                    .selector("ade-account-back")
                    .icon("chevron-left")
                    .stay_open()
                    .on_click(switch_page);
                return user_account::fill_account_menu(
                    menu.item(back),
                    email,
                    t.muted,
                    wallet,
                    vec![],
                    account,
                    general,
                );
            }
            let mut menu = menu;
            if let Some(header) = header {
                menu = menu.child_element(header).separator();
            }
            if !organizations.is_empty() {
                menu = menu.items(organizations).separator();
            }
            menu.item(
                MenuItem::new(tr("settings.sidebar.account"))
                    .selector("ade-personal-account")
                    .color(t.sidebar_text)
                    .trailing(
                        h_flex()
                            .gap(px(sp.normal))
                            .child(
                                div()
                                    .max_w(width * 0.6)
                                    .truncate()
                                    .text_size(px(theme::ty().left.meta))
                                    .text_color(t.muted)
                                    .child(email),
                            )
                            .child(Icon::new("chevron-right").small().color(t.muted)),
                    )
                    .stay_open()
                    .on_click(switch_page),
            )
        }
    }
}

#[cfg(feature = "dev-capture")]
fn account_fixture() -> cloud::PlanSnapshot {
    use serde_json::json;
    cloud::PlanSnapshot {
        organization: Some("o1".into()),
        can_manage_billing: Some(true),
        catalog: Some(serde_json::from_value(json!({
            "schema_version":"1.0","runtime":{"unit_seconds":60},
            "plans":[{"id":"enterprise_v2","name":"Team","price_per_seat_cents":4000,"currency":"USD"}]
        })).unwrap()),
        summary: Some(
            serde_json::from_value(json!({
                "org_id":"o1", "plan_id":"enterprise_v2", "seat_quantity":3, "status":"active",
                "current_period_end":"2027-01-01T12:00:00Z"
            }))
            .unwrap(),
        ),
        usage: Some(
            serde_json::from_value(json!({
                "runtime":{"org_id":"o1","allowance":{"consumed_units":14760,"granted_units":18000,
                    "reserved_units":0,"resets_at":"2027-01-01T12:00:00Z","unit_seconds":60}}
            }))
            .unwrap(),
        ),
        ..Default::default()
    }
}
