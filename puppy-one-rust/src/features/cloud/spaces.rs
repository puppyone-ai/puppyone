//! `useCloudSpaces` with `homepageCloudCatalogCache`'s spaces: the spaces
//! of the signed-in account, which decide each Cloud project's Homepage
//! group. Read for one account, deployment and session generation; a late
//! answer for another is dropped. The spaces an account last saw stand in
//! until it answers (names only; signing out removes them), and a failed
//! read keeps what the account already answered.
use crate::localization::t;
use crate::ui::components::SpaceMark;
use crate::workspace::cloud::livery::LiveryFamily;
use crate::workspace::cloud::spaces::{self, Space};
use gpui::*;

/// `SpaceMark` for `space`: renders its Space livery patch inside the rounded square.
pub fn mark(space: &Space) -> SpaceMark {
    SpaceMark::new(
        spaces::mark_tone(&space.id) as usize,
        spaces::mark_initial(&space.name),
    )
    .livery(space.livery())
}
/// `useSpaceName`: the account's own space reads "Personal".
pub fn name(space: &Space) -> String {
    spaces::display_name(space, t("settings.space.personal")).to_owned()
}

/// `status` of `useCloudSpaces`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    Loading,
    Ready,
    Error,
}

pub struct CloudSpaces {
    /// `[api, user, generation]` of the session read for.
    authority: Option<String>,
    /// What that authority answered, and whether the last read failed.
    own: Option<(String, Vec<Space>, bool)>,
    /// `[api, user]`'s spaces as the account last saw them.
    cached: Option<(String, Vec<Space>)>,
    epoch: u64,
    /// The authority a read is on its way for.
    reading: Option<String>,
    /// Where the account's last spaces are kept; none in tests unless given.
    pub cache_dir: Option<std::path::PathBuf>,
}

mod cache {
    use super::Space;
    use serde_json::{Value, json};
    use std::path::Path;

    const FILE: &str = "cloud-spaces.v1.json";

    /// `readCachedSpaces`: spaces written before v0.4.4 carry a `personal`
    /// or `team` kind; they read as spaces like any other.
    pub fn read(dir: &Path, scope: &str) -> Option<Vec<Space>> {
        let value: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
        if value["scope"].as_str() != Some(scope) {
            return None;
        }
        Some(
            value["spaces"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    if !matches!(s["kind"].as_str()?, "space" | "personal" | "team") {
                        return None;
                    }
                    Some(Space {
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
                            .and_then(|v| {
                                crate::workspace::cloud::livery::normalize_seed(Some(v))
                            }),
                    })
                })
                .collect(),
        )
    }
    /// `writeCachedSpaces`: the `CloudSpace` records as the product keeps them.
    pub fn write(dir: &Path, scope: &str, spaces: &[Space]) {
        let spaces: Vec<Value> = spaces
            .iter()
            .map(|s| {
                json!({"id": s.id, "name": s.name, "kind": "space",
                    "canCreateProjects": s.can_create_projects, "isDefault": s.is_default,
                    "role": s.role, "canManageSpace": s.can_manage_space, "planId": s.plan_id,
                    "liveryFamily": s.livery_family.map(|f| f.key()), "liverySeed": s.livery_seed})
            })
            .collect();
        // Without the cache the next launch waits for the spaces.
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
    mod tests {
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

struct Service(Entity<CloudSpaces>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<CloudSpaces> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let spaces = cx.new(|_| CloudSpaces {
        authority: None,
        own: None,
        cached: None,
        epoch: 0,
        reading: None,
        cache_dir: (!cfg!(test)).then(|| crate::platform::data_dir().join("cloud")),
    });
    cx.set_global(Service(spaces.clone()));
    spaces
}

/// The spaces, when the service has been made.
pub fn read(cx: &App) -> Option<&CloudSpaces> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

impl CloudSpaces {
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
            spaces::discover(&client)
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
    /// The spaces to group by: this session's answer (a ready one even when
    /// empty; a failed one only while it keeps spaces), else the account's
    /// last ones, else none.
    pub fn spaces(&self) -> &[Space] {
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
    /// The session the spaces were read for (`authority`), which fixes a
    /// publication intent.
    pub fn authority(&self) -> Option<&str> {
        self.authority.as_deref()
    }
    /// Optimistically update one Space's livery locally and in disk cache so
    /// every Header, ADE tray, `SpaceMark`, and Place menu chip reflects the
    /// choice on the very next frame without waiting for a catalog refetch.
    pub fn set_space_livery(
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
mod tests {
    use super::{CloudSpaces, Space, cache};
    use crate::workspace::cloud::livery::{LiveryFamily, LiverySpec};
    use gpui::{AppContext as _, TestAppContext};

    fn fixture_spaces() -> Vec<Space> {
        vec![
            Space {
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
            Space {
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
        let spaces = fixture_spaces();
        cache::write(dir.path(), scope, &spaces);

        let loaded = cache::read(dir.path(), scope).expect("cached spaces");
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
        let initial = fixture_spaces();

        let entity = cx.new(|_| CloudSpaces {
            authority: Some(authority.into()),
            own: Some((authority.into(), initial.clone(), false)),
            cached: Some((scope.into(), initial)),
            epoch: 1,
            reading: None,
            cache_dir: Some(dir.path().to_path_buf()),
        });

        entity.update(cx, |s, cx| {
            // Seed wraps modulo 10_000 and persists for Personal Space immediately.
            s.set_space_livery("org-personal", LiveryFamily::Tartan, 14_321, cx);
        });

        entity.read_with(cx, |s, _| {
            let personal = s.spaces().iter().find(|sp| sp.id == "org-personal").unwrap();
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
