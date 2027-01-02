//! One atomic owner file per (account, target registration). Legacy policies
//! are never rewritten. All writers, including approval requests, serialize.
use super::*;
use std::io::Write;
impl Server {
    fn path(&self) -> PathBuf {
        self.root
            .join(format!("access-{}-{}.json", self.account, self.device))
    }
    pub(super) fn lock_access(&self) -> Result<File, Error> {
        private::create_private_dir_all(&self.root).map_err(|_| DENIED)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join(".access.lock"))
            .map_err(|_| DENIED)?;
        file.lock().map_err(|_| DENIED)?;
        Ok(file)
    }
    pub(crate) fn load_access(&self) -> Result<State, Error> {
        let path = self.path();
        if !path.try_exists().map_err(|_| DENIED)? {
            return Ok(State {
                account: self.account,
                device: self.device,
                ..State::default()
            });
        }
        let f = private::open_path_nofollow_read(&path).map_err(|_| DENIED)?;
        if f.metadata().map_err(|_| DENIED)?.len() > 1024 * 1024 {
            return Err(DENIED);
        }
        let mut state: State = serde_json::from_reader(f).map_err(|_| DENIED)?;
        if state.account != self.account
            || state.device != self.device
            || state.revision == 0
            || state.rules.len() > 256
            || state.computers.len() > 1024
            || state.rules.iter().any(|r| {
                r.source.is_nil()
                    || r.source == self.device
                    || r.key.is_nil()
                    || (r.action == Action::List) != r.app.is_none()
                    || r.app.as_deref().is_some_and(|id| !valid_id(id))
                    || !matches!(
                        r.action,
                        Action::Run
                            | Action::List
                            | Action::Inspect
                            | Action::Skill
                            | Action::Describe
                    )
                    || matches!(r.decision, Decision::Once | Decision::Pending)
                        != r.expires.is_some()
                    || (r.decision == Decision::Once
                        && r.action == Action::Run
                        && r.fingerprint.is_none())
                    || (if r.app.as_deref() == Some("files") && r.action == Action::Run {
                        !r.operation
                            .as_deref()
                            .is_some_and(|op| files::OPS.contains(&op))
                            || (matches!(r.decision, Decision::Always | Decision::Once)
                                && !r.root.as_ref().is_some_and(|p| p.is_absolute()))
                    } else {
                        r.operation.is_some() || r.root.is_some()
                    })
            })
        {
            return Err(DENIED);
        }
        let time = now();
        state.rules.retain(|r| r.expires.is_none_or(|t| t > time));
        Ok(state)
    }
    pub(super) fn save_access(&self, state: &mut State) -> Result<(), Error> {
        state.revision = state.revision.checked_add(1).ok_or(DENIED)?;
        state.disabled.clear();
        state.apps.clear();
        let data = serde_json::to_vec(state).map_err(|_| DENIED)?;
        if data.len() > 1024 * 1024 {
            return Err(Error::Busy);
        }
        let tmp = self.root.join(format!(".access-{}", Uuid::new_v4()));
        let mut f = private::open_private_create_new(&tmp).map_err(|_| DENIED)?;
        let write = || -> std::io::Result<()> {
            f.write_all(&data)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, self.path())
        };
        if write().is_err() {
            let _ = fs::remove_file(tmp);
            return Err(Error::Unavailable);
        }
        Ok(())
    }
    pub(super) fn remove_spent(&self, s: &mut State) {
        s.rules.retain(|r| {
            r.decision != Decision::Once
                || matches!(
                    self.root.join(format!("used-{}", r.key)).try_exists(),
                    Ok(false)
                )
        });
    }
    pub(crate) fn edit_access(&self, revision: u64, edit: Edit) -> Result<State, Error> {
        if self.device.is_nil() || self.account.is_nil() {
            return Err(DENIED);
        }
        let _guard = self.lock_access()?;
        let mut state = self.load_access()?;
        // A busy or damaged package catalog must not prevent the owner
        // from blocking a source or revoking an existing rule.
        let mut apps = vec!["execute".to_owned(), "files".to_owned()];
        if bundled_driver().is_some() {
            apps.push("cua-driver".into());
        }
        if let Ok(manager) = Manager::open(&self.root) {
            apps.extend(
                manager
                    .catalog()
                    .filter(|p| manager.installed_path(&p.id).is_ok())
                    .map(|p| p.id.clone()),
            );
        }
        apps.sort();
        apps.dedup();
        self.remove_spent(&mut state);
        if !matches!(edit, Edit::Read) {
            if revision != state.revision {
                return Err(Error::VersionMismatch);
            }
            match edit {
                Edit::Read => unreachable!(),
                Edit::Requests(on) => {
                    state.requests = on;
                    if !on {
                        state
                            .rules
                            .retain(|r| !matches!(r.decision, Decision::Pending | Decision::Once));
                    }
                }
                Edit::Computer { source, direction } => {
                    if source.is_nil() || source == self.device {
                        return Err(DENIED);
                    }
                    if direction == Direction::Apps {
                        state.computers.remove(&source);
                    } else {
                        state.computers.insert(source, direction);
                        if state.computers.len() > 1024 {
                            return Err(Error::Busy);
                        }
                    }
                    state.rules.retain(|r| {
                        r.source != source
                            || !matches!(r.decision, Decision::Pending | Decision::Once)
                    });
                }
                Edit::Forget { key } => state.rules.retain(|r| r.key != key),
                Edit::Decide {
                    key,
                    decision,
                    root,
                } => {
                    let r = state
                        .rules
                        .iter()
                        .find(|r| r.key == key)
                        .cloned()
                        .ok_or(DENIED)?;
                    let mode = direction(&state, r.source);
                    if r.decision != Decision::Pending
                        || decision == Decision::Pending
                        || mode == Direction::Block
                        || (mode == Direction::Ask && decision == Decision::Always)
                    {
                        return Err(DENIED);
                    }
                    let root = if r.operation.is_some() && decision != Decision::Deny {
                        let path = root.ok_or(DENIED)?;
                        if !path.is_absolute() || !path.is_dir() {
                            return Err(DENIED);
                        }
                        let base = po_platform::platform::paths::canonical_user_path(&path)
                            .map_err(|_| DENIED)?;
                        let protected =
                            po_platform::platform::paths::canonical_user_path(&self.root)
                                .map_err(|_| DENIED)?;
                        if base.starts_with(&protected) || protected.starts_with(&base) {
                            return Err(DENIED);
                        }
                        Some(base)
                    } else if root.is_some() {
                        return Err(DENIED);
                    } else {
                        None
                    };
                    if decision == Decision::Deny {
                        state.rules.retain(|g| {
                            g.key == key
                                || g.source != r.source
                                || g.chat != r.chat
                                || g.action != r.action
                                || g.app != r.app
                                || g.operation != r.operation
                        });
                    }
                    let row = state
                        .rules
                        .iter_mut()
                        .find(|r| r.key == key)
                        .ok_or(DENIED)?;
                    row.root = root;
                    row.decision = decision;
                    row.expires = (decision == Decision::Once).then(|| now().saturating_add(600));
                    if decision != Decision::Once {
                        row.fingerprint = None;
                    }
                }
                Edit::Enabled { app, enabled } => {
                    if !apps.contains(&app) {
                        return Err(DENIED);
                    }
                    if enabled != self.enabled(&app) {
                        if enabled {
                            fs::remove_file(self.disabled(&app)).map_err(|_| DENIED)?;
                        } else {
                            File::create_new(self.disabled(&app)).map_err(|_| DENIED)?;
                        }
                    }
                    if !enabled {
                        state.rules.retain(|r| {
                            r.app.as_ref() != Some(&app)
                                || !matches!(r.decision, Decision::Pending | Decision::Once)
                        });
                    }
                }
            }
            self.save_access(&mut state)?;
        }
        state.disabled = apps
            .iter()
            .filter(|id| !self.enabled(id))
            .cloned()
            .collect();
        state.apps = apps;
        Ok(state)
    }
}
