//! Cloud Machines (`Personal Machine` and `Team Machine`) state machine and
//! disk cache (`cloud-spaces.v1.json`), without any UI runtime dependency.
//!
//! Callers drive [`CloudMachinesCore`] by passing an authority snapshot into
//! [`CloudMachinesCore::ensure_for_binding`] (or [`CloudMachinesCore::ensure`]),
//! running any returned [`MachinesJob`] off the UI thread, and feeding the
//! [`MachinesDone`] back into [`CloudMachinesCore::finish`].
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::workspace::cloud::{
    livery::{self, LiveryFamily},
    machines::{self, CloudMachine},
    services,
};
use std::path::PathBuf;
use std::sync::Arc;

/// `status` of [`CloudMachinesCore`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    Loading,
    Ready,
    Error,
}

/// Blocking work requested by [`CloudMachinesCore`].
pub struct MachinesJob {
    epoch: u64,
    authority: String,
    scope: String,
    client: services::Client,
}

impl MachinesJob {
    /// Executes the Cloud Machines discovery request off the UI thread.
    pub fn run(self) -> MachinesDone {
        let result = machines::discover(&self.client);
        MachinesDone {
            epoch: self.epoch,
            authority: self.authority,
            scope: self.scope,
            result,
        }
    }
}

/// Result of a completed [`MachinesJob`], passed back to [`CloudMachinesCore::finish`].
pub struct MachinesDone {
    epoch: u64,
    authority: String,
    scope: String,
    result: services::Result<Vec<CloudMachine>>,
}

/// Effect returned by [`CloudMachinesCore::ensure`].
#[derive(Default)]
pub struct MachinesStep {
    /// Whether callers should redraw / broadcast a change.
    pub notify: bool,
    /// Optional blocking discovery job to run off the UI thread.
    pub job: Option<MachinesJob>,
}

/// Account-scoped disk cache (`cloud-spaces.v1.json`) retained for downgrade
/// compatibility with earlier desktop releases.
pub mod cache {
    use super::CloudMachine;
    use serde_json::{Value, json};
    use std::path::Path;

    pub const FILE: &str = "cloud-spaces.v1.json";

    /// Reads cached Cloud Machines, accepting legacy `"space"`, `"personal"`,
    /// `"team"`, and `"machine"` kinds.
    pub fn read(dir: &Path, scope: &str) -> Option<Vec<CloudMachine>> {
        let value: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
        if value["scope"].as_str() != Some(scope) {
            return None;
        }
        Some(
            value["spaces"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    if !matches!(
                        s["kind"].as_str()?,
                        "space" | "personal" | "team" | "machine"
                    ) {
                        return None;
                    }
                    Some(CloudMachine {
                        id: s["id"].as_str()?.to_owned(),
                        name: s["name"].as_str()?.to_owned(),
                        is_default: s["isDefault"] == true,
                        role: s["role"].as_str().map(str::to_owned),
                        can_manage_space: s["canManageSpace"] == true,
                        can_create_projects: s["canCreateProjects"].as_bool()?,
                        plan_id: s["planId"].as_str().map(str::to_owned),
                        livery_family: s["liveryFamily"]
                            .as_str()
                            .and_then(crate::workspace::cloud::livery::LiveryFamily::parse),
                        livery_seed: s["liverySeed"]
                            .as_u64()
                            .and_then(|v| u32::try_from(v).ok())
                            .and_then(|v| crate::workspace::cloud::livery::normalize_seed(Some(v))),
                    })
                })
                .collect(),
        )
    }

    /// Writes cached Cloud Machine records (retaining `cloud-spaces.v1.json`
    /// wire layout for downgrade compatibility).
    pub fn write(dir: &Path, scope: &str, machines: &[CloudMachine]) {
        let spaces: Vec<Value> = machines
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "kind": "space",
                    "canCreateProjects": s.can_create_projects,
                    "isDefault": s.is_default,
                    "role": s.role,
                    "canManageSpace": s.can_manage_space,
                    "planId": s.plan_id,
                    "liveryFamily": s.livery_family.map(|f| f.key()),
                    "liverySeed": s.livery_seed,
                })
            })
            .collect();
        if std::fs::create_dir_all(dir).is_ok()
            && let Ok(bytes) = serde_json::to_vec(&json!({"scope": scope, "spaces": spaces}))
        {
            let _ = std::fs::write(dir.join(FILE), bytes);
        }
    }

    pub fn clear(dir: &Path) {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
}

/// Sans-IO state machine for the signed-in account's Cloud Machines (Spaces).
pub struct CloudMachinesCore {
    /// `[api, user, generation]` of the session read for.
    authority: Option<String>,
    /// What that authority answered, and whether the last read failed.
    own: Option<(String, Vec<CloudMachine>, bool)>,
    /// `[api, user]`'s Cloud Machines as the account last saw them.
    cached: Option<(String, Vec<CloudMachine>)>,
    epoch: u64,
    /// The authority a read is on its way for.
    reading: Option<String>,
    /// Where the account's last Cloud Machines are kept; none in tests unless given.
    pub cache_dir: Option<PathBuf>,
}

impl CloudMachinesCore {
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        Self {
            authority: None,
            own: None,
            cached: None,
            epoch: 0,
            reading: None,
            cache_dir,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_seeded(
        authority: Option<String>,
        own: Option<(String, Vec<CloudMachine>, bool)>,
        cached: Option<(String, Vec<CloudMachine>)>,
        epoch: u64,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            authority,
            own,
            cached,
            epoch,
            reading: None,
            cache_dir,
        }
    }

    /// `[api, user]`: the account, across its sessions.
    pub fn scope(binding: &Binding) -> String {
        serde_json::json!([binding.environment.api(), binding.user]).to_string()
    }

    /// `[api, user, epoch]`: one sign-in authority.
    pub fn authority_key(binding: &Binding) -> String {
        serde_json::json!([binding.environment.api(), binding.user, binding.epoch]).to_string()
    }

    /// Convenience wrapper over [`Self::ensure`] for a `(Broker, Binding)` pair.
    pub fn ensure_for_binding(
        &mut self,
        enabled: bool,
        visible: bool,
        retry: bool,
        signed_out: bool,
        account: Option<(Arc<Broker>, Binding)>,
    ) -> MachinesStep {
        let access = account.map(|(broker, binding)| {
            let authority = Self::authority_key(&binding);
            let scope = Self::scope(&binding);
            let client = services::Client::new(Arc::new(services::BrokerTransport {
                broker,
                binding,
                cancel: Cancellation::default(),
            }));
            (authority, scope, client)
        });
        self.ensure(enabled, visible, retry, signed_out, access)
    }

    /// Reads the spaces for the signed-in account once per authority while
    /// `enabled` and `visible`; `retry` reads again.
    pub fn ensure(
        &mut self,
        enabled: bool,
        visible: bool,
        retry: bool,
        signed_out: bool,
        access: Option<(String, String, services::Client)>,
    ) -> MachinesStep {
        if !enabled {
            return MachinesStep::default();
        }
        let Some((authority, scope, client)) = access else {
            if signed_out && let Some(dir) = &self.cache_dir {
                cache::clear(dir);
                self.cached = None;
            }
            if self.authority.take().is_some() {
                self.own = None;
                self.reading = None;
                self.epoch += 1;
                return MachinesStep {
                    notify: true,
                    job: None,
                };
            }
            return MachinesStep::default();
        };
        if self.cached.as_ref().map(|(s, _)| s) != Some(&scope) {
            self.cached = self
                .cache_dir
                .as_deref()
                .and_then(|dir| cache::read(dir, &scope))
                .map(|spaces| (scope.clone(), spaces));
        }
        let same = self.authority.as_ref() == Some(&authority);
        self.authority = Some(authority.clone());
        let answered = self.own.as_ref().is_some_and(|o| o.0 == authority);
        let asking = self.reading.as_ref() == Some(&authority);
        if !visible || (same && !retry && (answered || asking)) {
            return MachinesStep {
                notify: !same,
                job: None,
            };
        }
        self.reading = Some(authority.clone());
        self.epoch += 1;
        MachinesStep {
            notify: true,
            job: Some(MachinesJob {
                epoch: self.epoch,
                authority,
                scope,
                client,
            }),
        }
    }

    /// Applies the outcome of a [`MachinesJob`]. Returns `true` when state
    /// changed and callers should notify listeners.
    pub fn finish(&mut self, done: MachinesDone) -> bool {
        if self.epoch != done.epoch || self.authority.as_ref() != Some(&done.authority) {
            return false;
        }
        self.reading = None;
        match done.result {
            Ok(spaces) => {
                if let Some(dir) = &self.cache_dir {
                    cache::write(dir, &done.scope, &spaces);
                }
                self.cached = Some((done.scope, spaces.clone()));
                self.own = Some((done.authority, spaces, false));
            }
            // Keep what this account already answered.
            Err(_) => {
                let kept = self
                    .own
                    .take()
                    .filter(|o| o.0 == done.authority)
                    .map(|o| o.1)
                    .unwrap_or_default();
                self.own = Some((done.authority, kept, true));
            }
        }
        true
    }

    /// The Cloud Machines (`Personal Machine` first, then Team Machines): this
    /// session's answer, else the account's cached list, else empty.
    pub fn machines(&self) -> &[CloudMachine] {
        let own = self
            .own
            .as_ref()
            .filter(|o| Some(&o.0) == self.authority.as_ref() && (!o.2 || !o.1.is_empty()));
        match (own, &self.cached) {
            (Some(own), _) => &own.1,
            (None, Some((_, cached))) if self.authority.is_some() => cached,
            _ => &[],
        }
    }

    pub fn status(&self) -> Status {
        if self.authority.is_none() {
            return Status::SignedOut;
        }
        match self
            .own
            .as_ref()
            .filter(|o| Some(&o.0) == self.authority.as_ref())
        {
            Some((_, _, true)) => Status::Error,
            Some(_) => Status::Ready,
            None if self.cached.is_some() => Status::Ready,
            None => Status::Loading,
        }
    }

    /// The session the Cloud Machines were read for (`authority`), which fixes
    /// a publication intent.
    pub fn authority(&self) -> Option<&str> {
        self.authority.as_deref()
    }

    /// Optimistically update one Cloud Machine's livery locally and in disk
    /// cache. Returns `true` if any entry changed.
    pub fn set_machine_livery(&mut self, org_id: &str, family: LiveryFamily, seed: u32) -> bool {
        let safe_seed = seed % livery::LIVERY_SEED_MODULO;
        let mut changed = false;
        if let Some((_, list, _)) = &mut self.own {
            for space in list.iter_mut() {
                if space.id == org_id {
                    space.livery_family = Some(family);
                    space.livery_seed = Some(safe_seed);
                    changed = true;
                }
            }
        }
        if let Some((scope, list)) = &mut self.cached {
            let mut cached_changed = false;
            for space in list.iter_mut() {
                if space.id == org_id {
                    space.livery_family = Some(family);
                    space.livery_seed = Some(safe_seed);
                    cached_changed = true;
                    changed = true;
                }
            }
            if cached_changed && let Some(dir) = &self.cache_dir {
                cache::write(dir, scope, list);
            }
        }
        changed
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::cloud::auth::model::ApiRequest;
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct FakeTransport(Mutex<Result<Value, services::Error>>);

    impl services::Transport for FakeTransport {
        fn request(&self, _request: ApiRequest) -> services::Result<Value> {
            self.0.lock().unwrap().clone()
        }
    }

    fn client_returning(result: Result<Value, services::Error>) -> services::Client {
        services::Client::new(Arc::new(FakeTransport(Mutex::new(result))))
    }

    #[test]
    fn ensure_discover_finish_and_error_preserve_prior_machines() {
        let mut store = CloudMachinesCore::new(None);
        assert_eq!(store.status(), Status::SignedOut);

        let ok_client = client_returning(Ok(json!([
            {"id": "org-personal", "name": "Personal", "is_default": true, "role": "owner", "can_manage_space": true, "can_create_projects": true},
            {"id": "org-team", "name": "Design", "is_default": false, "role": "member", "can_manage_space": false, "can_create_projects": true}
        ])));
        let step = store.ensure(
            true,
            true,
            false,
            false,
            Some(("auth-1".into(), "scope-1".into(), ok_client.clone())),
        );
        assert!(step.notify);
        assert_eq!(store.status(), Status::Loading);
        let done = step.job.expect("discovery job").run();
        assert!(store.finish(done));
        assert_eq!(store.status(), Status::Ready);
        assert_eq!(store.machines().len(), 2);
        assert_eq!(store.machines()[0].id, "org-personal");

        // Second ensure without retry is a no-op once answered.
        let idle = store.ensure(
            true,
            true,
            false,
            false,
            Some(("auth-1".into(), "scope-1".into(), ok_client)),
        );
        assert!(!idle.notify && idle.job.is_none());

        // A failing retry reports Error while keeping last known machines.
        let err_client = client_returning(Err(services::Error::Unavailable));
        let retry = store.ensure(
            true,
            true,
            true,
            false,
            Some(("auth-1".into(), "scope-1".into(), err_client)),
        );
        let done = retry.job.expect("retry job").run();
        assert!(store.finish(done));
        assert_eq!(store.status(), Status::Error);
        assert_eq!(store.machines().len(), 2);

        // Sign-out clears authority and machines.
        let out = store.ensure(true, true, false, true, None);
        assert!(out.notify && out.job.is_none());
        assert_eq!(store.status(), Status::SignedOut);
        assert!(store.machines().is_empty());
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::workspace::cloud::livery::LiverySpec;
    use serde_json::json;

    #[test]
    fn disk_cache_hydrates_on_ensure_persists_livery_and_clears_on_sign_out() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scope = "scope-disk";
        let initial = vec![CloudMachine {
            id: "org-1".into(),
            name: "Personal".into(),
            is_default: true,
            role: Some("owner".into()),
            can_manage_space: true,
            can_create_projects: true,
            plan_id: Some("free".into()),
            livery_family: Some(LiveryFamily::Stars),
            livery_seed: Some(2048),
        }];
        cache::write(dir.path(), scope, &initial);

        struct NoopTransport;
        impl services::Transport for NoopTransport {
            fn request(
                &self,
                _request: crate::cloud::auth::model::ApiRequest,
            ) -> services::Result<serde_json::Value> {
                Ok(json!({"organizations": []}))
            }
        }
        let client = services::Client::new(Arc::new(NoopTransport));

        // Cold start hydrates from disk before the network job returns.
        let mut store = CloudMachinesCore::new(Some(dir.path().to_path_buf()));
        let step = store.ensure(
            true,
            false,
            false,
            false,
            Some(("auth-1".into(), scope.into(), client)),
        );
        assert!(step.notify && step.job.is_none());
        assert_eq!(store.status(), Status::Ready);
        assert_eq!(store.machines().len(), 1);
        assert_eq!(
            store.machines()[0].livery(),
            LiverySpec {
                family: LiveryFamily::Stars,
                seed: 2048,
            }
        );

        // Optimistic livery update persists immediately to disk.
        assert!(store.set_machine_livery("org-1", LiveryFamily::Tartan, 14_321));
        let persisted = cache::read(dir.path(), scope).expect("cached");
        assert_eq!(persisted[0].livery_family, Some(LiveryFamily::Tartan));
        assert_eq!(persisted[0].livery_seed, Some(4321));

        // Explicit sign-out removes the disk cache file.
        let out = store.ensure(true, false, false, true, None);
        assert!(out.notify);
        assert!(cache::read(dir.path(), scope).is_none());
    }

    /// `settingsSpace.test.ts`: cached legacy kinds read as spaces and
    /// stay with their account.
    #[test]
    fn cached_legacy_spaces_read_as_spaces_for_their_account_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(cache::FILE),
            serde_json::to_vec(&json!({"scope": "account-a", "spaces": [
                {"id": "a", "name": "A", "kind": "personal", "isDefault": true,
                    "canCreateProjects": true, "canManageSpace": true},
                {"id": "b", "name": "B", "kind": "team", "canCreateProjects": true,
                    "canManageSpace": false},
                {"id": "c", "name": "C", "kind": "other", "canCreateProjects": true},
            ]}))
            .unwrap(),
        )
        .unwrap();
        let restored = cache::read(dir.path(), "account-a").unwrap();
        assert_eq!(
            restored.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(
            restored
                .iter()
                .map(|s| s.can_manage_space)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert!(cache::read(dir.path(), "account-b").is_none());
        cache::write(dir.path(), "account-a", &restored);
        assert_eq!(cache::read(dir.path(), "account-a").unwrap(), restored);
    }

    #[test]
    fn space_cache_roundtrips_livery_for_personal_and_team_spaces() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scope = "https://api.puppyone.ai|user-1";
        let machines = vec![
            CloudMachine {
                id: "org-personal".into(),
                name: "Personal".into(),
                is_default: true,
                role: Some("owner".into()),
                can_manage_space: true,
                can_create_projects: true,
                plan_id: Some("free".into()),
                livery_family: Some(LiveryFamily::Stars),
                livery_seed: Some(2048),
            },
            CloudMachine {
                id: "org-team".into(),
                name: "Design Ops".into(),
                is_default: false,
                role: Some("member".into()),
                can_manage_space: false,
                can_create_projects: true,
                plan_id: Some("team".into()),
                livery_family: None,
                livery_seed: None,
            },
        ];
        cache::write(dir.path(), scope, &machines);

        let loaded = cache::read(dir.path(), scope).expect("cached machines");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "org-personal");
        assert!(loaded[0].is_default);
        assert_eq!(loaded[0].livery_family, Some(LiveryFamily::Stars));
        assert_eq!(loaded[0].livery_seed, Some(2048));
        assert_eq!(
            loaded[0].livery(),
            LiverySpec {
                family: LiveryFamily::Stars,
                seed: 2048,
            }
        );
        assert_eq!(loaded[1].id, "org-team");
        assert_eq!(loaded[1].livery_family, None);
        assert_eq!(loaded[1].livery_seed, None);
    }
}
