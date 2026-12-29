//! The selected computer has a separate lifetime from the open workspace.
//! Its management handle is valid only for the current login and workspace.
use super::*;
use crate::{
    features::settings::{ComputerAction, supported_project_name},
    ui::{
        components::ComputerShape,
        form_input::{InputEvent, TextInput},
    },
};
use po_client::{
    application::computers::cloud::project::ComputerSetting,
    cloud_access::{catalog::CloudEntry, computers::sandbox::SandboxError},
};
use std::collections::HashMap;

type Identities = HashMap<String, ComputerIdentity>;
type Marks = Box<dyn Fn(&[&str], &App) -> Option<Identities>>;
type Connection = Box<dyn Fn(&str, &App) -> (&'static str, bool)>;

pub(in crate::features::settings) struct CloudDetails {
    pub(in crate::features::settings::main) name: Entity<TextInput>,
    management: Option<cloud::Management>,
    audience: Option<String>,
    saved_name: Option<String>,
    renaming: bool,
    rename_failed: bool,
    marks: Option<Marks>,
    connection: Option<Connection>,
}

impl CloudDetails {
    pub(in crate::features::settings) fn new(
        window: &mut Window,
        cx: &mut Context<SettingsWorkspaceSurface>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("puppytwo.computer.namePlaceholder"),
                false,
                60,
                window,
                cx,
            );
            input.submit_on_enter = true;
            input
        });
        cx.subscribe(&name, |s, _, e: &InputEvent, cx| match e {
            InputEvent::Submit => s.submit_cloud_name(cx),
            InputEvent::Changed => {
                s.cloud_details.rename_failed = false;
                cx.notify();
            }
        })
        .detach();
        Self {
            name,
            management: None,
            audience: None,
            saved_name: None,
            renaming: false,
            rename_failed: false,
            marks: None,
            connection: None,
        }
    }
}

impl SettingsWorkspaceSurface {
    pub(crate) fn bind_computer_shelf<L: 'static, S: 'static>(
        &mut self,
        launcher: &Entity<L>,
        sessions: &Entity<S>,
        marks: impl Fn(&[&str], &App) -> Option<Identities> + 'static,
        connection: impl Fn(&str, &App) -> (&'static str, bool) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.cloud_details.marks = Some(Box::new(marks));
        self.cloud_details.connection = Some(Box::new(connection));
        cx.observe(launcher, |s, _, cx| {
            if s.page == Page::OtherComputers {
                cx.notify();
            }
        })
        .detach();
        cx.observe(sessions, |s, _, cx| {
            if s.page == Page::OtherComputers {
                cx.notify();
            }
        })
        .detach();
    }

    pub(super) fn computer_identities(&self, entries: &[CloudEntry], cx: &App) -> Identities {
        let ids = entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>();
        self.cloud_details
            .marks
            .as_ref()
            .and_then(|f| f(&ids, cx))
            .unwrap_or_else(|| {
                po_client::application::computers::identity::resolve_cloud_entries(entries)
            })
    }

    pub(super) fn cloud_status(&self, id: &str, cx: &App) -> (&'static str, bool) {
        let (key, online) = self
            .cloud_details
            .connection
            .as_ref()
            .map_or(("puppytwo.machine.cloudComputer", false), |f| f(id, cx));
        (tr(key), online)
    }

    pub(in crate::features::settings) fn clear_cloud_details(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.access_page, AccessPage::Cloud(_))
            && self.cloud_details.management.is_none()
        {
            return;
        }
        self.computer_page.clear();
        self.cloud_details.management = None;
        self.cloud_details.audience = None;
        self.cloud_details.saved_name = None;
        self.cloud_details.renaming = false;
        self.cloud_details.rename_failed = false;
        self.cloud_details.name.update(cx, |i, cx| {
            i.disabled = false;
            i.set_text("", cx);
        });
    }

    /// A cached tile can become actionable after its first fresh directory read.
    /// Changing a workspace, login or capability invalidates every old action.
    pub(in crate::features::settings) fn follow_shelf_catalog(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::OtherComputers {
            return;
        }
        let AccessPage::Cloud(id) = self.access_page.clone() else {
            return;
        };
        let catalog = cloud::global_catalog(cx);
        let current = catalog.read(cx);
        let entry = current
            .visible_projects(cx)
            .into_iter()
            .find(|e| e.id == id);
        let Some(entry) = entry.filter(|_| flags::cloud_enabled(&self.preferences, cx)) else {
            self.show_access_page(AccessPage::Overview, cx);
            return;
        };
        if current.management(&id, cx) != self.cloud_details.management {
            self.clear_cloud_details(cx);
            self.load_cloud_details(&id, cx);
        } else if self.cloud_details.saved_name.as_deref() != Some(&entry.name) {
            let details = &mut self.cloud_details;
            if !details.renaming
                && details.saved_name.as_deref() == Some(details.name.read(cx).text())
            {
                details
                    .name
                    .update(cx, |input, cx| input.set_text(entry.name.clone(), cx));
            }
            details.saved_name = Some(entry.name);
        }
    }

    pub(in crate::features::settings) fn load_cloud_details(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        if !flags::cloud_enabled(&self.preferences, cx) {
            return;
        }
        let catalog = cloud::global_catalog(cx);
        let Some(entry) = catalog
            .read(cx)
            .visible_projects(cx)
            .into_iter()
            .find(|e| e.id == id)
        else {
            return;
        };
        self.cloud_details.saved_name = Some(entry.name.clone());
        self.cloud_details
            .name
            .update(cx, |input, cx| input.set_text(entry.name, cx));
        let access = catalog.read(cx).management(id, cx);
        self.cloud_details.management = access.clone();
        self.load_cloud_computer(cx);
        let Some(access) = access.filter(cloud::Management::can_manage_members) else {
            return;
        };
        let worker = access.clone();
        let task = cx.background_spawn(async move { worker.access(None) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if !access.current() || s.cloud_details.management.as_ref() != Some(&access) {
                    return;
                }
                s.cloud_details.audience = Some(match result {
                    Ok(list) if list.organization_wide => cloud::active_organization(cx)
                        .map(|org| {
                            tf(
                                "settings.computers.everyone",
                                &[("workspace", cloud::machine_name(org).into())],
                            )
                        })
                        .unwrap_or_else(|| tr("hosts.agent.state.unknown").to_owned()),
                    Ok(list) => tf(
                        "settings.computers.people",
                        &[(
                            "count",
                            crate::localization::Arg::Number(list.members.len() as i64),
                        )],
                    ),
                    Err(_) => tr("hosts.agent.state.unknown").to_owned(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_cloud_name(&mut self, cx: &mut Context<Self>) {
        let details = &mut self.cloud_details;
        let Some(grant) = details
            .management
            .clone()
            .filter(cloud::Management::can_rename)
        else {
            return;
        };
        let name = details.name.read(cx).text().trim().to_owned();
        if details.renaming || !supported_project_name(&name) {
            return;
        }
        let catalog = cloud::global_catalog(cx);
        let id = grant.project().to_owned();
        if !catalog.read(cx).fresh
            || catalog.read(cx).management(&id, cx).as_ref() != Some(&grant)
            || !catalog
                .read(cx)
                .visible_projects(cx)
                .iter()
                .any(|p| p.id == id && p.name != name)
        {
            return;
        }
        details.renaming = true;
        details.rename_failed = false;
        details.name.update(cx, |input, cx| {
            input.disabled = true;
            cx.notify();
        });
        cx.notify();
        let worker = grant.clone();
        let request = cx.background_spawn(async move { worker.rename(name) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |s, cx| {
                if !grant.current() || catalog.read(cx).management(&id, cx).as_ref() != Some(&grant)
                {
                    return;
                }
                if let Ok(name) = &result {
                    catalog.update(cx, |c, cx| c.apply_rename(&id, name, cx));
                }
                if s.cloud_details.management.as_ref() != Some(&grant) {
                    return;
                }
                s.cloud_details.renaming = false;
                s.cloud_details.rename_failed = result.is_err();
                s.cloud_details.name.update(cx, |input, cx| {
                    input.disabled = false;
                    if let Ok(name) = result {
                        input.set_text(name, cx);
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn hosted_panel(
        &self,
        id: &str,
        entries: &[CloudEntry],
        identities: &Identities,
        catalog: &cloud::CloudCatalog,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let Some(entry) = entries.iter().find(|e| e.id == id) else {
            return panel();
        };
        let Some(identity) = identities.get(id) else {
            return panel();
        };
        let details = &self.cloud_details;
        let management = details
            .management
            .as_ref()
            .filter(|m| catalog.fresh && m.project() == id && m.current());
        let editable = management.filter(|m| m.can_rename());
        let mut name = line(t, None, "puppytwo.inspector.fieldName");
        if editable.is_some() {
            let typed = details.name.read(cx).text().trim();
            name = name
                .child(
                    div()
                        .debug_selector(|| "computers-name".into())
                        .w(px(220.))
                        .max_w(relative(0.55))
                        .min_w_0()
                        .child(details.name.clone()),
                )
                .when(typed != entry.name, |row| {
                    row.child(
                        Button::new("computers-save-name")
                            .debug_selector(|| "computers-save-name".into())
                            .label(tr("settings.space.save"))
                            .disabled(details.renaming || !supported_project_name(typed))
                            .on_click(cx.listener(|s, _, _, cx| s.submit_cloud_name(cx))),
                    )
                });
        } else {
            name = name.child(fixed(t, entry.name.clone()));
        }
        let mut looks = h_flex().gap(px(2.)).min_w_0().flex_wrap().justify_end();
        use ComputerShape::*;
        let mut choices = [IMacG4, IMacG3, NextCube, Mac1984, AppleII, Spectrum];
        if !choices.contains(&identity.shape) {
            choices[0] = identity.shape;
        }
        for shape in choices {
            let icon = ComputerIdentity {
                shape,
                ..identity.clone()
            };
            let selected = identity.shape == shape;
            if editable.is_none() && !selected {
                continue;
            }
            let selector = format!("computers-shape-{}", shape.id());
            let button = gpui_kit::base::Button::new(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .accessibility_label(shape.real_name())
                .tooltip(tooltip(shape.real_name()))
                .flex()
                .size(px(30.))
                .rounded(px(7.))
                .items_center()
                .justify_center()
                .when(selected, |d| d.bg(t.selected))
                .child(ComputerMark::from_identity(&icon).size(20.).still(true));
            looks = looks.child(button.when_some(editable.cloned(), |b, management| {
                b.cursor(theme::clickable_cursor())
                    .hover(move |d| d.bg(t.hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !selected && management.can_rename() {
                            cx.emit(SettingsEvent::Computer(ComputerAction::SetShape {
                                management: management.clone(),
                                shape,
                            }));
                        }
                    }))
            }));
        }
        let top = panel()
            .child(name)
            .when(details.rename_failed, |d| {
                d.child(SettingsNote::new(tr("settings.computers.renameFailed")).danger())
            })
            .child(line(t, None, "puppytwo.computer.looksLike").child(looks));
        let audience = if management.is_some_and(cloud::Management::can_manage_members) {
            details
                .audience
                .clone()
                .unwrap_or_else(|| tr("common.status.loading").to_owned())
        } else {
            tr("hosts.agent.state.unknown").to_owned()
        };
        let mut permissions = panel()
            .pt(px(10.))
            .child(line(t, Some("users"), "settings.computers.who").child(fixed(t, audience)));
        if flags::cloud_screen_enabled(&self.preferences, cx) {
            permissions = permissions.child(self.hosted_screen(id, editable, t, cx));
        }
        if let Some(err) = self.computer_page.error {
            permissions = permissions.child(retry_row(
                "cloud-settings-retry",
                match err {
                    SandboxError::PlanRequired => "cloud.settings.computer.planRequired",
                    SandboxError::HoursExhausted => "cloud.message.workspace-hours-exhausted",
                    SandboxError::Busy => "cloud.settings.computer.workbenchBusy",
                    SandboxError::Failed => "cloud.settings.computer.failed",
                },
                cx,
                |s, _, _, cx| s.load_cloud_computer(cx),
            ));
        }
        let mut body = v_flex()
            .w_full()
            .child(top)
            .child(rule(t))
            .child(permissions);
        if let Ok(access) = catalog.delete_permission(id, cx) {
            let action = ComputerAction::DeleteCloud {
                management: access,
                name: entry.name.clone(),
            };
            body = body.child(rule(t)).child(
                panel().pt(px(10.)).child(
                    line(t, None, "settings.computers.deleteAll").child(
                        Button::new("computers-delete")
                            .debug_selector(|| "computers-delete".into())
                            .variant(ButtonVariant::OutlineDanger)
                            .label(tr("settings.computers.delete"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SettingsEvent::Computer(action.clone()))
                            })),
                    ),
                ),
            );
        }
        body
    }

    fn hosted_screen(
        &self,
        id: &str,
        editable: Option<&cloud::Management>,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let row = line(t, Some("monitor"), "settings.computers.screen");
        let Some(settings) = self.computer_page.loaded.as_ref() else {
            return row.child(fixed(
                t,
                tr(if self.computer_page.error.is_some() {
                    "hosts.agent.state.unknown"
                } else {
                    "common.status.loading"
                }),
            ));
        };
        let sandbox = settings.value();
        if sandbox.desktop_entitled == Some(false) && flags::payments_enabled(&self.preferences, cx)
        {
            return row.child(self.upgrade_link(t, cx));
        }
        let on = sandbox.stream_enabled();
        let label = |on| {
            if on {
                "settings.computers.on"
            } else {
                "hosts.settings.off"
            }
        };
        let Some(grant) = editable.filter(|_| self.computer_page.saving.is_none()) else {
            return row.child(fixed(t, tr(label(on))));
        };
        let options = [false, true]
            .into_iter()
            .map(|value| {
                let host = cx.weak_entity();
                let grant = grant.clone();
                choice(
                    format!("computers-cloud-screen-{value}"),
                    label(value),
                    on == value,
                )
                .on_click(move |_, cx| {
                    if value == on || !grant.can_rename() {
                        return;
                    }
                    let _ = host.update(cx, |s, cx| {
                        if s.cloud_details.management.as_ref() == Some(&grant) {
                            s.save_cloud_computer(ComputerSetting::Stream, value, cx);
                        }
                    });
                })
            })
            .collect();
        row.child(value_menu(
            format!("computers-screen-{id}"),
            tr("settings.computers.screen"),
            tr(label(on)),
            options,
            t,
        ))
    }
}
