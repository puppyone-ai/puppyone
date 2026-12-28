//! GPUI projects the managed wallet from the same store used by Chat and
//! the Agent. Account and checkout requests have a single owner.
#[cfg(test)]
#[path = "../../../../../../tests/regression/model-connections/component/po_app/model_connections/managed/tests.rs"]
mod component_tests;
#[cfg(test)]
pub(crate) mod test_support;

use super::store::ModelConnectionsStore;
use gpui::*;
use po_client::cloud_access::model_connections::ManagedComputeSnapshot;
pub use po_client::cloud_access::model_connections::{
    TopUp,
    wallet::{Reason, money},
};

enum Source {
    Store(Entity<ModelConnectionsStore>),
    #[cfg(test)]
    Scripted(Box<test_support::Scripted>),
}

pub struct ManagedCompute {
    source: Source,
    pub snapshot: ManagedComputeSnapshot,
    pub sign_in_failed: bool,
    _account: Option<Subscription>,
}

struct Service(Entity<ManagedCompute>);
impl Global for Service {}
/// The app's compute wallet, projected directly from [`super::store::ModelConnectionsStore`]
/// so Settings, Chat and `AgentEngine` share one wallet state and never duplicate requests.
pub fn global(cx: &mut App) -> Entity<ManagedCompute> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let store = super::store::global(cx);
    let entity = cx.new(|cx| ManagedCompute::from_store(store, cx));
    cx.set_global(Service(entity.clone()));
    entity
}

#[cfg(all(test, feature = "dev-capture"))]
pub(crate) fn install(hooks: test_support::Hooks, cx: &mut App) -> Entity<ManagedCompute> {
    let entity = cx.new(|_| ManagedCompute::scripted(hooks));
    cx.set_global(Service(entity.clone()));
    entity
}

impl ManagedCompute {
    fn from_store(store: Entity<ModelConnectionsStore>, cx: &mut Context<Self>) -> Self {
        let snapshot = store.read(cx).snapshot().managed.clone();
        let account = cx.observe(&store, |compute: &mut Self, store, cx| {
            compute.project(store.read(cx).snapshot().managed.clone(), cx);
        });
        Self {
            source: Source::Store(store),
            snapshot,
            sign_in_failed: false,
            _account: Some(account),
        }
    }

    fn project(&mut self, next: ManagedComputeSnapshot, cx: &mut Context<Self>) {
        if (next.signed_in, &next.session_key)
            != (self.snapshot.signed_in, &self.snapshot.session_key)
        {
            self.sign_in_failed = false;
        }
        self.snapshot = next;
        cx.notify();
    }

    pub(crate) fn matches_account(&self, cx: &App) -> bool {
        let Some((broker, _)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        broker.signed_in_binding().is_some_and(|binding| {
            self.snapshot.signed_in
                && self.snapshot.session_key.as_ref().is_some_and(|key| {
                    *key == po_client::cloud_access::account::reservation::key(&binding)
                })
        })
    }

    pub fn refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        match &self.source {
            Source::Store(store) => store.read(cx).refresh_managed(force),
            #[cfg(test)]
            Source::Scripted(_) => self.refresh_script(force, cx),
        }
    }

    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        self.sign_in_failed = !match &self.source {
            Source::Store(_) => crate::features::cloud::account::sign_in_or_reopen(cx),
            #[cfg(test)]
            Source::Scripted(script) => script.sign_in(),
        };
        cx.notify();
    }

    pub(crate) fn resume_top_up(&self, reopen: bool, cx: &mut App) {
        let Some(key) = self
            .snapshot
            .session_key
            .as_ref()
            .filter(|_| self.matches_account(cx))
        else {
            return;
        };
        let url = match &self.source {
            Source::Store(store) => store.read(cx).service().resume_top_up(key),
            #[cfg(test)]
            Source::Scripted(_) => None,
        };
        if reopen && let Some(url) = url {
            cx.open_url(&url);
        }
    }

    pub fn checkout(&mut self, pack: String, cx: &mut Context<Self>) {
        match &self.source {
            Source::Store(store) => store.read(cx).service().checkout(
                pack,
                Box::new(|url| {
                    let _ = crate::platform::desktop::open_url(&url);
                }),
            ),
            #[cfg(test)]
            Source::Scripted(_) => self.checkout_script(pack, cx),
        }
    }
}
