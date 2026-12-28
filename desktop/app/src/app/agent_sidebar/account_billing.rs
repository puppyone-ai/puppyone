//! The avatar opens the current workspace. Personal AI credit lives in Account.
use super::*;
use crate::features::{cloud, flags, settings::usage_summary};
use crate::ui::components::{Button, ButtonVariant, MachineMarkSize, SurfaceElevation};
use po_client::cloud_access::organizations::PlanKey;

const ORGANIZATION_MENU_WIDTH: f32 = 300.;

pub(super) struct Readings {
    namespace: String,
    org: String,
    members: Option<usize>,
    snapshot: Option<cloud::PlanSnapshot>,
    // Closing the menu, switching workspaces and signing out all retire these reads.
    _members: Task<()>,
    _billing: Option<Task<()>>,
}

impl Readings {
    fn current(&self, cx: &App) -> bool {
        cloud::active_organization(cx).is_some_and(|org| org.id == self.org)
            && cloud::account::broker_and_binding(cx)
                .is_some_and(|(_, b)| cloud::billing_namespace(&b) == self.namespace)
    }
}

impl AgentSidebar {
    #[cfg(feature = "dev-capture")]
    pub(in crate::app) fn lab_open_workspace(&mut self, cx: &mut Context<Self>) {
        self.account_menu_open = true;
        self.load_account_billing(cx);
        cx.notify();
    }

    pub(super) fn load_account_billing(&mut self, cx: &mut Context<Self>) {
        self.account_billing = None;
        let Some((_, binding)) = cloud::account::broker_and_binding(cx) else {
            return;
        };
        let Some(org) = cloud::active_organization(cx).map(|m| m.id.clone()) else {
            return;
        };
        let ns = cloud::billing_namespace(&binding);
        let space = cloud::selected_space(&org, cx);
        let roster = cx.background_spawn(async move {
            let space = space?;
            let count = space.members().ok()?.len();
            Some((space, count))
        });
        let members = cx.spawn(async move |this, cx| {
            let Some((space, count)) = roster.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                if space.current()
                    && let Some(r) = s.account_billing.as_mut().filter(|r| r.current(cx))
                {
                    r.members = Some(count);
                    cx.notify();
                }
            });
        });
        let billing = if flags::payments_enabled(&self.preferences, cx)
            && let Some(client) = cloud::billing_client(cx)
        {
            let cached = cloud::cached_billing(&ns, &org, cx);
            let read = cached.clone();
            let id = org.clone();
            let task = cx
                .background_spawn(async move { cloud::fetch_billing(&client, &id, &read, false) });
            Some(cx.spawn(async move |this, cx| {
                let loaded = task.await;
                let _ = this.update(cx, |s, cx| {
                    if let Some(r) = s.account_billing.as_mut().filter(|r| r.current(cx)) {
                        r.snapshot = Some(cloud::settle_billing(
                            &r.namespace,
                            &r.org,
                            cached,
                            loaded,
                            cx,
                        ));
                        cx.notify();
                    }
                });
            }))
        } else {
            None
        };
        self.account_billing = Some(Readings {
            namespace: ns,
            org,
            members: None,
            snapshot: None,
            _members: members,
            _billing: billing,
        });
    }

    pub(super) fn close_account_menu(&mut self) {
        self.account_menu_open = false;
        self.account_billing = None;
    }

    pub(super) fn organization_menu(
        &self,
        email: String,
        t: Theme,
        cx: &Context<Self>,
    ) -> impl FnOnce(Menu, &mut Window, &mut App) -> Menu + 'static {
        let active = cloud::active_organization(cx);
        #[cfg(feature = "dev-capture")]
        let fixture = crate::lab::billing_frame("account").then(|| {
            po_client::cloud_access::organizations::OrganizationMembership {
                id: "o1".into(),
                name: "Acme Research".into(),
                can_manage_space: true,
                ..Default::default()
            }
        });
        #[cfg(feature = "dev-capture")]
        let active = fixture.as_ref().or(active);
        let readings = self.account_billing.as_ref().filter(|r| r.current(cx));
        let snapshot = readings
            .filter(|_| flags::payments_enabled(&self.preferences, cx))
            .and_then(|r| r.snapshot.as_ref());
        #[cfg(feature = "dev-capture")]
        let sample = fixture.as_ref().map(|_| crate::lab::account_fixture());
        #[cfg(feature = "dev-capture")]
        let snapshot = sample.as_ref().or(snapshot);
        let members = readings.and_then(|r| r.members);
        #[cfg(feature = "dev-capture")]
        let members = fixture.as_ref().map(|_| 4).or(members);
        let authority = cloud::current_memberships(cx)
            .and_then(|m| m.authority())
            .map(str::to_owned);
        let host = cx.weak_entity();
        let org = active.cloned();
        let plan = active.and_then(|org| snapshot.and_then(|s| usage_summary(s, &org.id)));
        let show_plan = active.is_some_and(|org| {
            snapshot.is_some_and(|s| {
                s.can_manage_billing == Some(true) && s.organization.as_deref() == Some(&org.id)
            })
        });
        move |menu, window, _| {
            let width = px(ORGANIZATION_MENU_WIDTH)
                .min(window.viewport_size().width - px(visuals::spacing().panel));
            let mut menu = menu
                .variant(MenuVariant::SidebarAction)
                .elevation(SurfaceElevation::Project)
                .keyboard_navigation()
                .radius(visuals::corners().panel)
                .w(width)
                .max_w(width);
            let meta = theme::ty().left.meta;
            let sp = visuals::spacing();
            let Some(org) = org else {
                // A login may have no workspaces, or the directory may still be loading.
                let nav = host.clone();
                return menu
                    .item(
                        MenuItem::new(tr("settings.sidebar.account"))
                            .selector("ade-personal-account")
                            .icon("user-round")
                            .on_click(move |_, cx| {
                                let _ = nav.update(cx, |s, cx| {
                                    s.close_account_menu();
                                    cx.emit(AgentSidebarEvent::OpenSettings(Page::Account));
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(sign_out_row(email, width, t));
            };
            let plan_name = plan.as_ref().map(|p| p.name.clone()).or_else(|| {
                org.plan_id
                    .as_ref()
                    .map(|id| tr(&format!("native.plan.name.{}", PlanKey::of(id).key())).to_owned())
            });
            let name = cloud::machine_name(&org);
            let create_host = host.clone();
            let header = MenuItem::new(name.clone())
                .selector("ade-workspace-switcher")
                .color(t.text)
                .icon_element(cloud::machine_mark(&org).size(MachineMarkSize::Large))
                .label_view(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name)
                        .into_any_element(),
                )
                .trailing(
                    Icon::new("chevrons-up-down")
                        .with_size(px(visuals::sidebar().detail_icon))
                        .color(t.subtle),
                )
                .submenu(move |window, cx| {
                    let host = create_host.clone();
                    let items = user_account::organization_items(cx, false, move |_, cx| {
                        let _ = host.update(cx, |s, cx| {
                            s.close_account_menu();
                            cx.emit(AgentSidebarEvent::CreateOrganization);
                            cx.notify();
                        });
                    });
                    Menu::new("ade-workspaces")
                        .variant(MenuVariant::SidebarAction)
                        .elevation(SurfaceElevation::Project)
                        .keyboard_navigation()
                        .radius(visuals::corners().panel)
                        .ml(px(sp.field))
                        .min_w(px(236.).min(window.viewport_size().width - px(sp.panel)))
                        .items(items)
                });
            #[cfg(feature = "dev-capture")]
            let header = header.open_submenu(
                std::env::var("PUPPYONE_CAPTURE_SCENARIO")
                    .is_ok_and(|s| s.split(';').any(|step| step.ends_with("/menu-flyout"))),
            );
            menu = menu.item(if let Some(name) = plan_name {
                header.detail(name)
            } else {
                header
            });
            let go = |billing: bool| {
                let target = org.id.clone();
                let authority = authority.clone();
                let host = host.clone();
                move |cx: &mut App| {
                    if authority.is_none()
                        || cloud::current_memberships(cx).and_then(|m| m.authority())
                            != authority.as_deref()
                    {
                        return;
                    }
                    let Some(org) = cloud::active_organization(cx).filter(|o| o.id == target)
                    else {
                        return;
                    };
                    let action = if billing {
                        AgentSidebarEvent::ManagePlan(target.clone())
                    } else {
                        AgentSidebarEvent::Members {
                            organization: target.clone(),
                            invite: org.can_manage_space,
                        }
                    };
                    let _ = host.update(cx, |s, cx| {
                        s.close_account_menu();
                        cx.emit(action);
                        cx.notify();
                    });
                }
            };
            if let Some(plan) = &plan {
                if let Some(hours) = &plan.hours {
                    menu = menu.child_element(
                        hours
                            .view("ade-hours-meter", true, t)
                            .px(px(sp.normal))
                            .pt(px(sp.inline))
                            .pb(px(sp.field)),
                    );
                }
                if plan.payment_failed {
                    let check = go(true);
                    menu = menu.child_element(
                        v_flex()
                            .w_full()
                            .gap(px(sp.inline))
                            .px(px(sp.normal))
                            .pb(px(sp.normal))
                            .text_color(t.danger)
                            .child(tr("settings.menu.paymentFailed"))
                            .child(
                                Button::new("ade-account-payment")
                                    .debug_selector(|| "ade-account-payment".into())
                                    .label(tr("settings.menu.checkPayment"))
                                    .on_click(move |_, _, cx| check(cx)),
                            ),
                    );
                } else if let Some((price, benefits)) = &plan.pro_offer {
                    let hot = plan.hours.as_ref().is_some_and(|h| h.low());
                    let upgrade = go(true);
                    menu = menu.child_element(
                        div().w_full().px(px(sp.normal)).pb(px(sp.normal)).child(
                            v_flex()
                                .w_full()
                                .p(px(sp.normal))
                                .pl(px(sp.content))
                                .rounded(px(visuals::corners().card))
                                .border_1()
                                .bg(if hot {
                                    theme::fade(t.accent, 0.1)
                                } else {
                                    t.control
                                })
                                .border_color(if hot {
                                    theme::fade(t.accent, 0.3)
                                } else {
                                    t.divider
                                })
                                .gap(px(sp.mark))
                                .text_size(px(meta))
                                .line_height(px(visuals::lines().body))
                                .text_color(t.muted)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap(px(sp.control))
                                        .child(
                                            div()
                                                .text_size(px(theme::ty().left.content))
                                                .text_color(t.text)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(tr("native.plan.name.pro")),
                                        )
                                        .child(div().flex_1().min_w_0().child(price.clone()))
                                        .child(
                                            Button::new("ade-account-upgrade")
                                                .debug_selector(|| "ade-account-upgrade".into())
                                                .variant(if hot {
                                                    ButtonVariant::OutlinePrimary
                                                } else {
                                                    ButtonVariant::Outline
                                                })
                                                .label(tr("settings.menu.upgrade"))
                                                .on_click(move |_, _, cx| upgrade(cx)),
                                        ),
                                )
                                .child(benefits.clone()),
                        ),
                    );
                }
            }
            menu = menu.separator();
            if show_plan {
                let billing = go(true);
                menu = menu.item(
                    MenuItem::new(tr("native.organization.billing"))
                        .selector("ade-account-plan")
                        .icon("credit-card")
                        .color(t.text)
                        .on_click(move |_, cx| billing(cx)),
                );
            }
            let people = go(false);
            let manager = org.can_manage_space;
            let mut row = MenuItem::new(tr(if manager {
                "native.space.inviteTitle"
            } else {
                "settings.nav.members"
            }))
            .selector("ade-account-members")
            .icon(if manager { "user-plus" } else { "users" })
            .color(t.text)
            .on_click(move |_, cx| people(cx));
            if let Some(count) = members {
                let number = if manager {
                    tf(
                        "settings.menu.members",
                        &[("count", Arg::Number(count as i64))],
                    )
                } else {
                    count.to_string()
                };
                row = row.trailing(div().text_size(px(meta)).text_color(t.muted).child(number));
            }
            menu.item(row)
                .separator()
                .item(sign_out_row(email, width, t))
        }
    }
}

fn sign_out_row(email: String, width: Pixels, t: Theme) -> MenuItem {
    MenuItem::new(tr("settings.account.signOut"))
        .selector("ade-account-sign-out")
        .icon("log-out")
        .color(t.text)
        .trailing(
            div()
                .max_w(width * 0.60)
                .truncate()
                .text_size(px(theme::ty().left.meta))
                .text_color(t.muted)
                .child(email),
        )
        .on_click(|_, cx| user_account::sign_out(cx))
}
