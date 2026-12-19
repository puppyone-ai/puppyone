//! GPUI shell for Cloud Machines (`Personal Machine` and `Team Machine`),
//! delegating all state transitions and `cloud-spaces.v1.json` caching to
//! `po_client::features::cloud::machines_store::CloudMachinesCore`.
use crate::localization::t;
use crate::ui::components::MachineMark;
use crate::workspace::cloud::livery::LiveryFamily;
use crate::workspace::cloud::machines::{self, CloudMachine};
use gpui::*;
pub use po_client::features::cloud::machines_store::{CloudMachinesCore, Status};
use std::ops::{Deref, DerefMut};

/// `MachineMark` for `machine`: a tinted rounded square with the Space's
/// initial letter (per-computer livery lives strictly on each computer's
/// composer banner and appearance settings, never on Space/Header marks).
pub fn mark(machine: &CloudMachine) -> MachineMark {
    MachineMark::new(
        machines::mark_tone(&machine.id) as usize,
        machines::mark_initial(&machine.name),
    )
}

/// Display name: the account's own default Cloud Machine reads "Personal Machine".
pub fn name(machine: &CloudMachine) -> String {
    machines::display_name(machine, t("settings.space.personal")).to_owned()
}

pub struct CloudMachines {
    core: CloudMachinesCore,
}

impl Deref for CloudMachines {
    type Target = CloudMachinesCore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for CloudMachines {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

struct Service(Entity<CloudMachines>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<CloudMachines> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let machines = cx.new(|_| CloudMachines {
        core: CloudMachinesCore::new(
            (!cfg!(test)).then(|| crate::platform::data_dir().join("cloud")),
        ),
    });
    cx.set_global(Service(machines.clone()));
    machines
}

/// The Cloud Machines, when the service has been made.
pub fn read(cx: &App) -> Option<&CloudMachines> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

impl CloudMachines {
    /// Reads the spaces for the signed-in account once per authority while
    /// `enabled` and `visible`; `retry` reads again.
    pub fn ensure(&mut self, enabled: bool, visible: bool, retry: bool, cx: &mut Context<Self>) {
        if enabled && crate::features::cloud::account::signing_in(cx) {
            return;
        }
        let account = crate::features::cloud::account::broker_and_binding(cx);
        let signed_out = crate::features::cloud::account::status(cx)
            == Some(crate::cloud::auth::Status::SignedOut);
        let expected = account.as_ref().map(|(_, binding)| binding.clone());
        let step = self
            .core
            .ensure_for_binding(enabled, visible, retry, signed_out, account);
        if let Some(job) = step.job {
            let task = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    if expected.as_ref().is_some_and(|binding| {
                        crate::features::cloud::account::binding_is_current(cx, binding)
                    }) && s.core.finish(done)
                    {
                        cx.notify();
                    }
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
    pub fn set_machine_livery(
        &mut self,
        org_id: &str,
        family: LiveryFamily,
        seed: u32,
        cx: &mut Context<Self>,
    ) {
        if self.core.set_machine_livery(org_id, family, seed) {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_app/cloud/machines.rs"]
mod integration_tests;
