//! The warm [`Hub`]s an app keeps: one per Cloud storage identity and
//! sign-in (`storage#instance#epoch`). Every chat on one computer shares its
//! Hub (connection, history, personal-Agent client); a new sign-in builds a
//! new one instead of reusing a Hub bound to the old account. Desktop's
//! hosted chats and the phone bridge each hold one pool.
use super::controller::{Hub, storage_dir};
use crate::workspace::cloud::agent::{AgentTarget, BATCH_WAIT, BrokerTransport, Client};
use crate::workspace::cloud::{agent_compute_api, services};
use std::collections::HashMap;
use std::sync::Arc;

/// Warm Hubs by sign-in identity, and the latest one for each computer.
#[derive(Default)]
pub struct HubPool {
    hubs: HashMap<String, Arc<Hub>>,
    by_project: HashMap<String, Arc<Hub>>,
}

impl HubPool {
    /// The Hub for `target`, built on first use. A `workbench` that arrives
    /// later (the computer woke) attaches to the same Hub in place.
    /// `published` runs when the computer's chats change (a new chat, a new
    /// title); a reused Hub keeps the callback it was built with.
    pub fn register(
        &mut self,
        target: &AgentTarget,
        published: Box<dyn Fn() + Send + Sync>,
    ) -> Arc<Hub> {
        self.register_with(
            key(target),
            &target.project,
            target.workbench.as_deref(),
            || build(target, published),
        )
    }

    fn register_with(
        &mut self,
        key: String,
        project: &str,
        workbench: Option<&str>,
        build: impl FnOnce() -> Arc<Hub>,
    ) -> Arc<Hub> {
        let hub = self.hubs.entry(key).or_insert_with(build).clone();
        if let Some(workbench) = workbench {
            hub.attach_workbench(workbench.to_owned());
        }
        self.by_project.insert(project.to_owned(), hub.clone());
        hub
    }

    /// Whether `target`'s sign-in already has a Hub (so `register` reuses it).
    pub fn is_warm(&self, target: &AgentTarget) -> bool {
        self.hubs.contains_key(&key(target))
    }

    /// The latest Hub registered for computer `project`.
    pub fn hub_for(&self, project: &str) -> Option<Arc<Hub>> {
        self.by_project.get(project).cloned()
    }

    /// Computers with a warm Hub, in no particular order.
    pub fn projects(&self) -> impl Iterator<Item = &str> {
        self.by_project.keys().map(String::as_str)
    }

    /// Forgets one computer's Hubs (it was deleted).
    pub fn remove_project(&mut self, project: &str) {
        self.by_project.remove(project);
        self.hubs.retain(|_, hub| hub.project() != project);
    }

    /// Forgets every Hub (signed out, or the account changed).
    pub fn clear(&mut self) {
        self.hubs.clear();
        self.by_project.clear();
    }
}

/// `storage#instance#epoch`: one Hub per workspace identity and sign-in.
fn key(target: &AgentTarget) -> String {
    format!(
        "{}#{}#{}",
        target.storage, target.binding.instance, target.binding.epoch
    )
}

/// A Hub that reads and writes through the signed-in account, with the
/// personal-Agent client that syncs the user's own CLIs' chats.
fn build(target: &AgentTarget, published: Box<dyn Fn() + Send + Sync>) -> Arc<Hub> {
    let transport = Arc::new(BrokerTransport {
        broker: target.broker.clone(),
        binding: target.binding.clone(),
        cancel: Default::default(),
        wait: BATCH_WAIT,
    });
    let hub = Hub::new_with_user(
        Client::new_optional(transport, target.project.clone(), target.workbench.clone()),
        target.storage.clone(),
        storage_dir(),
        Some(target.binding.user.clone()),
        published,
    );
    hub.set_personal_agent_client(agent_compute_api::Client::new(Arc::new(
        services::BrokerTransport {
            broker: target.broker.clone(),
            binding: target.binding.clone(),
            cancel: Default::default(),
        },
    )));
    hub
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::cloud::auth::Cancellation;
    use crate::cloud::auth::model::ApiRequest;
    use crate::workspace::cloud::agent::{Error, Event, Transport};
    use serde_json::{Value, json};

    struct Silent;
    impl Transport for Silent {
        fn request(&self, _: ApiRequest) -> Result<Value, Error> {
            Ok(json!([]))
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            Ok(Vec::new())
        }
    }

    fn hub(project: &str, dir: &tempfile::TempDir) -> Arc<Hub> {
        Hub::new(
            Client::new_optional(Arc::new(Silent), project.into(), None),
            format!("puppyone-cloud://api/user/{project}/root/"),
            dir.path().to_path_buf(),
            Box::new(|| {}),
        )
    }

    #[test]
    fn one_hub_per_sign_in_reused_until_the_sign_in_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut pool = HubPool::default();
        let mut built = 0;
        let first = pool.register_with("s#i#1".into(), "p1", None, || {
            built += 1;
            hub("p1", &dir)
        });
        let again = pool.register_with("s#i#1".into(), "p1", Some("wb-1"), || {
            built += 1;
            hub("p1", &dir)
        });
        assert!(
            Arc::ptr_eq(&first, &again),
            "the same sign-in reuses its Hub"
        );
        assert_eq!(built, 1);

        let renewed = pool.register_with("s#i#2".into(), "p1", None, || {
            built += 1;
            hub("p1", &dir)
        });
        assert_eq!(built, 2, "a new sign-in epoch builds a new Hub");
        assert!(Arc::ptr_eq(&pool.hub_for("p1").unwrap(), &renewed));
    }

    #[test]
    fn removing_a_computer_or_clearing_forgets_its_hubs() {
        let dir = tempfile::tempdir().unwrap();
        let mut pool = HubPool::default();
        pool.register_with("a#i#1".into(), "p1", None, || hub("p1", &dir));
        pool.register_with("b#i#1".into(), "p2", None, || hub("p2", &dir));
        let mut projects: Vec<_> = pool.projects().collect();
        projects.sort();
        assert_eq!(projects, ["p1", "p2"]);

        pool.remove_project("p1");
        assert!(pool.hub_for("p1").is_none());
        let mut rebuilt = false;
        pool.register_with("a#i#1".into(), "p1", None, || {
            rebuilt = true;
            hub("p1", &dir)
        });
        assert!(rebuilt, "a removed computer's Hub is not reused");

        pool.clear();
        assert!(pool.hub_for("p1").is_none() && pool.hub_for("p2").is_none());
    }
}
