//! Cloud Machines (`Personal Machine` and `Team Machine`) of the signed-in
//! account, shared across IDE View (Homepage, Header, Settings) and ADE View
//! (left sidebar `Machine → Space → Card → Session` and composer place picker).
//! Disk cache keeps reading/writing `cloud-spaces.v1.json` for backward
//! compatibility.
use crate::localization::t;
use crate::ui::components::MachineMark;
use crate::workspace::cloud::livery::LiveryFamily;
use crate::workspace::cloud::machines::{self, CloudMachine};
use gpui::*;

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

/// `status` of `CloudMachines`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    Loading,
    Ready,
    Error,
}

pub struct CloudMachines {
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
    pub cache_dir: Option<std::path::PathBuf>,
}

mod cache {
    use super::CloudMachine;
    use serde_json::{Value, json};
    use std::path::Path;

    const FILE: &str = "cloud-spaces.v1.json";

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
                json!({"id": s.id, "name": s.name, "kind": "space",
                    "canCreateProjects": s.can_create_projects, "isDefault": s.is_default,
                    "role": s.role, "canManageSpace": s.can_manage_space, "planId": s.plan_id,
                    "liveryFamily": s.livery_family.map(|f| f.key()), "liverySeed": s.livery_seed})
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

    #[cfg(test)]
    mod integration_tests {
        use super::*;
        use core::prelude::v1::test;

        /// `settingsSpace.test.ts`: cached legacy kinds read as spaces and
        /// stay with their account.
        #[test]
        fn cached_legacy_spaces_read_as_spaces_for_their_account_only() {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(
                dir.path().join(FILE),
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
            let restored = read(dir.path(), "account-a").unwrap();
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
            assert!(read(dir.path(), "account-b").is_none());
            write(dir.path(), "account-a", &restored);
            assert_eq!(read(dir.path(), "account-a").unwrap(), restored);
        }
    }
}

struct Service(Entity<CloudMachines>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<CloudMachines> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let machines = cx.new(|_| CloudMachines {
        authority: None,
        own: None,
        cached: None,
        epoch: 0,
        reading: None,
        cache_dir: (!cfg!(test)).then(|| crate::platform::data_dir().join("cloud")),
    });
    cx.set_global(Service(machines.clone()));
    machines
}

/// The Cloud Machines, when the service has been made.
pub fn read(cx: &App) -> Option<&CloudMachines> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

impl CloudMachines {
    /// `[api, user]`: the account, across its sessions.
    fn scope(binding: &crate::cloud::auth::model::Binding) -> String {
        serde_json::json!([binding.environment.api(), binding.user]).to_string()
    }
    /// Reads the spaces for the signed-in account once per authority while
    /// `enabled` and `visible`; `retry` reads again.
    pub fn ensure(&mut self, enabled: bool, visible: bool, retry: bool, cx: &mut Context<Self>) {
        // The spaces are shared by every window, as each window's own
        // `useCloudSpaces` reads the same account: a window with Cloud off
        // reads nothing and leaves them to the others (it never shows them).
        if !enabled {
            return;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            if crate::features::cloud::account::status(cx)
                == Some(crate::cloud::auth::Status::SignedOut)
                && let Some(dir) = &self.cache_dir
            {
                cache::clear(dir);
                self.cached = None;
            }
            if self.authority.take().is_some() {
                self.own = None;
                cx.notify();
            }
            return;
        };
        let authority =
            serde_json::json!([binding.environment.api(), binding.user, binding.epoch]).to_string();
        let scope = Self::scope(&binding);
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
            if !same {
                cx.notify();
            }
            return;
        }
        self.reading = Some(authority.clone());
        self.epoch += 1;
        let epoch = self.epoch;
        let task = cx.background_executor().spawn(async move {
            let client = crate::workspace::cloud::services::Client::new(std::sync::Arc::new(
                crate::workspace::cloud::services::BrokerTransport {
                    broker,
                    binding,
                    cancel: Default::default(),
                },
            ));
            machines::discover(&client)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch || s.authority.as_ref() != Some(&authority) {
                    return;
                }
                s.reading = None;
                match result {
                    Ok(spaces) => {
                        if let Some(dir) = &s.cache_dir {
                            cache::write(dir, &scope, &spaces);
                        }
                        s.cached = Some((scope, spaces.clone()));
                        s.own = Some((authority, spaces, false));
                    }
                    // Keep what this account already answered.
                    Err(_) => {
                        let kept = s
                            .own
                            .take()
                            .filter(|o| o.0 == authority)
                            .map(|o| o.1)
                            .unwrap_or_default();
                        s.own = Some((authority, kept, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
        let safe_seed = seed % crate::workspace::cloud::livery::LIVERY_SEED_MODULO;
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
        if changed {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod integration_tests {
    use super::{CloudMachine, CloudMachines, cache};
    use crate::workspace::cloud::livery::{LiveryFamily, LiverySpec};
    use gpui::{AppContext as _, TestAppContext};

    fn fixture_machines() -> Vec<CloudMachine> {
        vec![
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
        ]
    }

    #[test]
    fn space_cache_roundtrips_livery_for_personal_and_team_spaces() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scope = "https://api.puppyone.ai|user-1";
        let machines = fixture_machines();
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

    #[gpui::test]
    fn set_space_livery_updates_optimistically_and_persists_to_cache(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("tempdir");
        let scope = "https://api.puppyone.ai|user-1";
        let authority = "https://api.puppyone.ai|user-1|1";
        let initial = fixture_machines();

        let entity = cx.new(|_| CloudMachines {
            authority: Some(authority.into()),
            own: Some((authority.into(), initial.clone(), false)),
            cached: Some((scope.into(), initial)),
            epoch: 1,
            reading: None,
            cache_dir: Some(dir.path().to_path_buf()),
        });

        entity.update(cx, |s, cx| {
            // Seed wraps modulo 10_000 and persists for Personal Machine immediately.
            s.set_machine_livery("org-personal", LiveryFamily::Tartan, 14_321, cx);
        });

        entity.read_with(cx, |s, _| {
            let personal = s
                .machines()
                .iter()
                .find(|sp| sp.id == "org-personal")
                .unwrap();
            assert_eq!(
                personal.livery(),
                LiverySpec {
                    family: LiveryFamily::Tartan,
                    seed: 4321,
                }
            );
        });

        let persisted = cache::read(dir.path(), scope).expect("cache written");
        let personal = persisted.iter().find(|sp| sp.id == "org-personal").unwrap();
        assert_eq!(personal.livery_family, Some(LiveryFamily::Tartan));
        assert_eq!(personal.livery_seed, Some(4321));
    }
}
