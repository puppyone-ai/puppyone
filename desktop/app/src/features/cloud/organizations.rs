//! Organization memberships for GPUI,
//! delegating all state transitions and `cloud-spaces.v1.json` caching to
//! `po_client::application::account::organizations_store::OrganizationStore`.
use crate::localization::t;
use crate::ui::components::MachineMark;
use gpui::*;
pub use po_client::application::account::organizations_store::{OrganizationStore, Status};
use po_client::cloud_access::livery::LiveryFamily;
use po_client::cloud_access::organizations::{self, OrganizationMembership};
use std::ops::{Deref, DerefMut};

/// `MachineMark` for `machine`: a tinted rounded square with the Space's
/// initial letter (per-computer livery lives strictly on each computer's
/// composer banner and appearance settings, never on Space/Header marks).
pub fn mark(machine: &OrganizationMembership) -> MachineMark {
    MachineMark::new(
        organizations::mark_tone(&machine.id) as usize,
        organizations::mark_initial(&machine.name),
    )
}

/// Preserve the organization name, including the current default.
pub fn name(machine: &OrganizationMembership) -> String {
    organizations::display_name(machine, t("settings.space.personal")).to_owned()
}

pub struct CloudOrganizations {
    core: OrganizationStore,
    // Creation can finish before the new membership is discoverable.
    created: Option<(String, String)>,
}

impl Deref for CloudOrganizations {
    type Target = OrganizationStore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for CloudOrganizations {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

/// A deliberate change of workspace, never a membership refresh or login.
pub struct OrganizationSwitched;
impl EventEmitter<OrganizationSwitched> for CloudOrganizations {}

struct Service(Entity<CloudOrganizations>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<CloudOrganizations> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let machines = cx.new(|_| CloudOrganizations {
        created: None,
        core: OrganizationStore::new(
            (!cfg!(test)).then(|| crate::platform::data_dir().join("cloud")),
        ),
    });
    cx.set_global(Service(machines.clone()));
    machines
}

/// The Cloud Machines, when the service has been made.
pub fn read(cx: &App) -> Option<&CloudOrganizations> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

/// Resolve against this login before exposing a cached organization to a view.
pub fn current(cx: &App) -> Option<&CloudOrganizations> {
    let (_, binding) = super::account::broker_and_binding(cx)?;
    let store = read(cx)?;
    (store.authority()? == OrganizationStore::authority_key(&binding)).then_some(store)
}

pub fn selected_space(
    id: &str,
    cx: &App,
) -> Option<po_client::application::account::spaces::Space> {
    let (broker, login) = super::account::broker_and_binding(cx)?;
    po_client::application::account::spaces::Space::selected(current(cx)?, broker, login, id)
}

pub fn active(cx: &App) -> Option<&OrganizationMembership> {
    current(cx)?.active_organization()
}

/// The selector may show a cached label while creation is unavailable.
pub fn creation_organization(cx: &App) -> Option<&OrganizationMembership> {
    if !super::account::capabilities(cx).cloud_computers {
        return None;
    }
    current(cx)?.active_for_creation()
}

pub fn switch(authority: &str, id: &str, cx: &mut App) -> bool {
    if current(cx).and_then(|m| m.authority()) != Some(authority) {
        return false;
    }
    let Some(changed) = global(cx).update(cx, |m, cx| {
        let changed = m.core.active_organization().is_none_or(|org| org.id != id);
        if !m.core.select_organization(authority, id) {
            return None;
        }
        m.created = None;
        if changed {
            cx.emit(OrganizationSwitched);
            cx.notify();
        }
        Some(changed)
    }) else {
        return false;
    };
    if changed {
        // The account catalog also backs live connections. Keep it, but
        // supersede outstanding reads and discover machines created elsewhere.
        super::catalog::memberships_changed(true, cx);
    }
    true
}

impl CloudOrganizations {
    pub fn after_creation(&mut self, id: String, cx: &mut Context<Self>) {
        self.ensure(true, true, true, cx);
        self.created = self.authority().map(|key| (key.to_owned(), id));
    }

    /// Reads the spaces for the signed-in account once per authority while
    /// `enabled` and `visible`; `retry` reads again.
    pub fn ensure(&mut self, enabled: bool, visible: bool, retry: bool, cx: &mut Context<Self>) {
        self.load(enabled, visible, retry, 0, cx);
    }

    fn load(
        &mut self,
        enabled: bool,
        visible: bool,
        retry: bool,
        attempt: usize,
        cx: &mut Context<Self>,
    ) {
        let deployment = super::account::deployment(cx);
        let enabled = enabled && deployment.capabilities().cloud_computers;
        if enabled && super::account::establishing_login(cx) {
            return;
        }
        let withdraw = deployment.cloud_withdrawn()
            || super::account::status(cx)
                == Some(po_client::cloud_access::account::Status::SignedOut);
        if !enabled || withdraw {
            self.created = None;
        }
        let account = super::account::broker_and_binding(cx).filter(|_| enabled && !withdraw);
        let expected = account.as_ref().map(|(_, binding)| binding.clone());
        let step = self
            .core
            .ensure_for_binding(true, visible, retry, withdraw, account);
        if let Some(job) = step.job {
            let task = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    let Some(binding) =
                        expected.filter(|binding| super::account::binding_is_current(cx, binding))
                    else {
                        return;
                    };
                    if !super::account::capabilities(cx).cloud_computers {
                        return;
                    }
                    let Some(update) = s.core.apply(done) else {
                        return;
                    };
                    if let Some((key, id)) = s.created.take() {
                        s.core.select_organization(&key, &id);
                    }
                    if let Some(ticket) = update.retry {
                        let delay = po_client::application::computers::cloud::projects::retry_delay(
                            attempt,
                        );
                        let timer = cx.background_executor().timer(delay);
                        cx.spawn(async move |this, cx| {
                            timer.await;
                            let _ = this.update(cx, |store, cx| {
                                if store.core.retry_current(ticket)
                                    && super::account::binding_is_current(cx, &binding)
                                {
                                    store.load(true, true, true, attempt.saturating_add(1), cx);
                                }
                            });
                        })
                        .detach();
                    } else if s.core.project_memberships().is_some() {
                        // Read the resulting projection after releasing this entity.
                        cx.defer(move |cx| {
                            super::catalog::memberships_changed(update.refresh_projects, cx)
                        });
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if step.notify {
            cx.notify();
        }
    }

    /// Optimistically update one Cloud Machine's livery locally and in disk
    /// cache so every Header, ADE tray, `MachineMark`, and Place menu chip
    /// reflects the choice on the very next frame.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn set_organization_livery(
        &mut self,
        org_id: &str,
        family: LiveryFamily,
        seed: u32,
        cx: &mut Context<Self>,
    ) {
        if self.core.set_organization_livery(org_id, family, seed) {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_app/cloud/organizations.rs"]
mod integration_tests;
