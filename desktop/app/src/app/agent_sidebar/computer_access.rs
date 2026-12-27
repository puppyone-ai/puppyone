//! The computer menu can point at a machine other than the selected chat.
//! Keep access requests bound to that exact computer and signed-in account.
use super::*;
use crate::{
    app::command::Escape,
    features::cloud::{account, services_client},
    ui::components::{Button, ButtonVariant, SurfaceFrame},
};
use po_client::cloud_access::{
    account::model::Binding,
    services::{Client, Error},
    organizations::Member,
};
use gpui_kit::base::{POPUP_PRIORITY, Positioner};

pub(super) struct AccessPanel {
    project: CloudEntry,
    binding: Binding,
    at: Point<Pixels>,
    focus: FocusHandle,
    state: AccessState,
}

enum AccessState {
    Loading(Task<()>),
    Ready(AccessList, Option<Change>),
    Failed,
}

struct AccessList {
    members: Vec<Member>,
    candidates: Option<Vec<Member>>,
    organization_wide: bool,
}

#[derive(Clone)]
enum Change {
    Grant(Member),
    Remove(Member),
}

impl AccessList {
    fn load(client: &Client, id: &str, org: Option<&str>, me: &str) -> Result<Self, Error> {
        let project = client.project(id)?;
        if !project.can("project.member.manage") {
            return Err(Error::Invalid("project.member.manage"));
        }
        let members = client.project_members(id)?;
        let organization_wide = project.visibility.as_deref() == Some("org");
        let candidates = if organization_wide {
            Some(Vec::new())
        } else {
            org.and_then(|org| client.members(org).ok())
                .map(|mut list| {
                    list.retain(|m| {
                        m.user_id != me && !members.iter().any(|a| a.user_id == m.user_id)
                    });
                    list.sort_by_cached_key(|m| m.label().to_lowercase());
                    list
                })
        };
        Ok(Self {
            members,
            candidates,
            organization_wide,
        })
    }
}

impl AgentSidebar {
    pub(super) fn open_access(
        &mut self,
        entry: &CloudEntry,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let Some((_, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.access = Some(AccessPanel {
            project: entry.clone(),
            binding,
            at,
            focus,
            state: AccessState::Failed,
        });
        self.load_access(false, cx);
    }

    pub(super) fn access_current(&self, cx: &App) -> bool {
        self.access.as_ref().is_some_and(|panel| {
            account::binding_is_current(cx, &panel.binding)
                && self
                    .catalog
                    .read(cx)
                    .visible_projects(cx)
                    .iter()
                    .any(|entry| {
                        entry.id == panel.project.id
                            && entry.org == panel.project.org
                            && entry.can_manage_members
                    })
        })
    }

    fn load_access(&mut self, confirm: bool, cx: &mut Context<Self>) {
        if !self.access_current(cx) {
            self.access = None;
            cx.notify();
            return;
        }
        let Some(panel) = self.access.as_mut() else {
            return;
        };
        let change = match (&panel.state, confirm) {
            (AccessState::Ready(_, Some(change)), true) => Some(change.clone()),
            (_, true) | (AccessState::Loading(_), _) => return,
            _ => None,
        };
        let Some(client) = services_client(cx) else {
            panel.state = AccessState::Failed;
            cx.notify();
            return;
        };
        let id = panel.project.id.clone();
        let org = panel.project.org.clone();
        let binding = panel.binding.clone();
        let user = binding.user.clone();
        let request = cx.background_executor().spawn(async move {
            match change {
                Some(Change::Grant(person)) => {
                    client.add_project_member(&id, &person.user_id, "editor")?
                }
                Some(Change::Remove(person)) => {
                    client.remove_project_member(&id, &person.user_id)?
                }
                None => {}
            }
            AccessList::load(&client, &id, org.as_deref(), &user)
        });
        // Dropping the panel cancels its completion, including on a fast reopen.
        panel.state = AccessState::Loading(cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |s, cx| {
                if !account::binding_is_current(cx, &binding) {
                    return;
                }
                if let Some(panel) = &mut s.access {
                    panel.state = match result {
                        Ok(list) => AccessState::Ready(list, None),
                        Err(_) => AccessState::Failed,
                    };
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn select_change(&mut self, change: Option<Change>, cx: &mut Context<Self>) {
        if let Some(AccessPanel {
            state: AccessState::Ready(_, pending),
            ..
        }) = &mut self.access
        {
            *pending = change;
            cx.notify();
        }
    }

    fn access_row(
        &self,
        person: &Member,
        role: Option<&str>,
        change: Option<Change>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let key = format!("machine-access-{}", person.user_id);
        h_flex()
            .w_full()
            .items_center()
            .gap(px(visuals::spacing().inline))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(person.label().to_owned()),
            )
            .when_some(role, |d, role| {
                d.child(div().text_color(t.muted).child(role.to_owned()))
            })
            .when_some(change, |d, change| {
                let label = match change {
                    Change::Grant(_) => tr("native.agentsAdd.add"),
                    Change::Remove(_) => tr("puppytwo.computer.removeMember"),
                };
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .debug_selector({
                            let key = key.clone();
                            move || key.clone()
                        })
                        .child(
                            Button::new(SharedString::from(key))
                                .small()
                                .variant(ButtonVariant::Ghost)
                                .label(label)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.select_change(Some(change.clone()), cx)
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_access(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let panel = self.access.as_ref()?;
        if !self.access_current(cx) {
            return None;
        }
        let t = cx.palette();
        let caption = |text: &'static str| {
            div()
                .text_color(t.muted)
                .text_size(px(theme::ty().left.meta))
                .child(text)
        };
        let retry = || {
            Button::new("access-reload")
                .small()
                .label(tr("ade.newMachine.retry"))
                .on_click(cx.listener(|s, _, _, cx| s.load_access(false, cx)))
        };
        let mut body = v_flex()
            .id("access-list")
            .w_full()
            .max_h(px(320.))
            .overflow_y_scroll()
            .gap(px(visuals::spacing().normal));
        match &panel.state {
            AccessState::Loading(_task) => {
                body = body.child(caption(tr("puppytwo.computer.loadingAccess")))
            }
            AccessState::Failed => {
                body = body
                    .child(caption(tr("puppytwo.computer.accessFailed")))
                    .child(retry())
            }
            AccessState::Ready(_, Some(change)) => {
                let (person, action, variant) = match change {
                    Change::Grant(m) => (
                        m,
                        tr("puppytwo.computer.grantEdit"),
                        ButtonVariant::FilledPrimary,
                    ),
                    Change::Remove(m) => (
                        m,
                        tr("puppytwo.computer.removeMember"),
                        ButtonVariant::OutlineDanger,
                    ),
                };
                body = body
                    .child(div().truncate().child(person.label().to_owned()))
                    .when_some(person.email.clone(), |d, email| {
                        d.child(div().truncate().text_color(t.muted).child(email))
                    })
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap(px(visuals::spacing().inline))
                            .child(
                                Button::new("access-cancel")
                                    .small()
                                    .label(tr("ade.newMachine.cancel"))
                                    .on_click(cx.listener(|s, _, _, cx| s.select_change(None, cx))),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .debug_selector(|| "access-confirm".into())
                                    .child(
                                        Button::new("access-confirm")
                                            .small()
                                            .variant(variant)
                                            .label(action)
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.load_access(true, cx)),
                                            ),
                                    ),
                            ),
                    );
            }
            AccessState::Ready(list, None) => {
                if list.organization_wide {
                    body = body.child(caption(tr("puppytwo.computer.organizationWide")));
                }
                for m in &list.members {
                    let role = match m.role.as_str() {
                        "admin" => tr("puppytwo.computer.admin"),
                        "editor" => tr("puppytwo.computer.editor"),
                        "viewer" => tr("native.space.role.viewer"),
                        _ => &m.role,
                    };
                    let remove = (!list.organization_wide
                        && m.user_id != panel.binding.user
                        && matches!(m.role.as_str(), "editor" | "viewer"))
                    .then(|| Change::Remove(m.clone()));
                    body = body.child(self.access_row(m, Some(role), remove, cx));
                }
                match &list.candidates {
                    Some(list) if !list.is_empty() => {
                        body = body.child(caption(tr("puppytwo.computer.teammates")));
                        for m in list {
                            body = body.child(self.access_row(
                                m,
                                None,
                                Some(Change::Grant(m.clone())),
                                cx,
                            ));
                        }
                    }
                    None => {
                        body = body
                            .child(caption(tr("puppytwo.computer.accessFailed")))
                            .child(retry())
                    }
                    _ => {}
                }
            }
        }
        let sheet = SurfaceFrame::menu("machine-access")
            .debug_selector(|| "machine-access".into())
            .w(px(324.))
            .p(px(visuals::components().sidebar.customization))
            .absorb_mouse_down()
            .track_focus(&panel.focus)
            .on_action(cx.listener(|s, _: &Escape, _, cx| {
                s.access = None;
                cx.notify();
            }))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.access = None;
                cx.notify();
            }))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(visuals::spacing().normal))
                    .text_size(px(theme::ty().left.content))
                    .text_color(t.text)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(visuals::spacing().tight))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(panel.project.name.clone()),
                            )
                            .child(
                                Button::new("access-done")
                                    .small()
                                    .variant(ButtonVariant::Ghost)
                                    .label(tr("native.chatApps.done"))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.access = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(caption(tr("ade.newMachine.access")))
                    .child(body),
            );
        Some(
            deferred(
                Positioner::corner(Anchor::TopLeft, panel.at)
                    .margin(px(visuals::spacing().normal))
                    .child(sheet),
            )
            .with_priority(POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}
