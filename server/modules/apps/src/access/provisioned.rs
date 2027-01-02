//! Read-only compatibility with provisioned local.json and policy.json.
//! A missing remote file admits only owner-managed decisions. A present but
//! invalid file denies access even when the approval inbox is enabled.
use super::*;

impl Server {
    pub(crate) fn policy(&self) -> Result<Policy, Error> {
        self.read_policy(None)
    }
    pub(crate) fn read_policy(&self, installed: Option<&Manager>) -> Result<Policy, Error> {
        let local = self.account.is_nil() && self.device.is_nil();
        if local && matches!(self.root.join("local.json").try_exists(), Ok(false)) {
            // Only the signed-in OS user's authenticated control socket can reach
            // this catalog. Never implicitly authorize a remote user or execution.
            let manager = installed.ok_or(Error::PermissionDenied)?;
            let mut ids = vec!["execute", "files", "cua-driver"];
            ids.extend(manager.catalog().map(|p| p.id.as_str()));
            let mut grants = vec![];
            for id in ids {
                for action in [
                    Action::List,
                    Action::Inspect,
                    Action::Search,
                    Action::Skill,
                    Action::Describe,
                    Action::Enable,
                    Action::Disable,
                ] {
                    grants.push(Grant {
                        caller: "local".into(),
                        id: id.into(),
                        action,
                        operation: None,
                        root: None,
                        workdir: None,
                        env: vec![],
                        detach: false,
                        once: None,
                    });
                }
            }
            return Ok(Policy {
                account: self.account,
                device: self.device,
                grants,
            });
        }
        if !local && matches!(self.root.join("policy.json").try_exists(), Ok(false)) {
            let state = self.load_access()?;
            if state.revision == 0 || (!state.requests && state.rules.is_empty()) {
                return Err(Error::PermissionDenied);
            }
            return Ok(Policy {
                account: self.account,
                device: self.device,
                grants: Vec::new(),
            });
        }
        let f = File::open(
            self.root
                .join(if local { "local.json" } else { "policy.json" }),
        )
        .map_err(|_| Error::PermissionDenied)?;
        if f.metadata().map_err(|_| Error::PermissionDenied)?.len() > 1024 * 1024 {
            return Err(Error::PermissionDenied);
        }
        let policy: Policy = serde_json::from_reader(f).map_err(|_| Error::PermissionDenied)?;
        if policy.account != self.account
            || policy.device != self.device
            || policy.grants.is_empty()
            || policy.grants.iter().any(|g| {
                !valid_id(&g.id)
                    || (if local {
                        g.caller != "local"
                    } else {
                        Uuid::parse_str(g.caller.strip_prefix("chat/").unwrap_or(&g.caller))
                            .is_err()
                    })
                    || g.workdir.as_ref().is_some_and(|p| {
                        !p.is_absolute() || g.id == "files" || g.action != Action::Run
                    })
                    || (if g.id == "files" && g.action == Action::Run {
                        g.root.as_ref().is_none_or(|p| !p.is_absolute())
                            || !g.env.is_empty()
                            || g.operation
                                .as_deref()
                                .is_none_or(|op| !files::OPS.contains(&op))
                    } else {
                        g.operation.is_some() || g.root.is_some()
                    })
            })
        {
            return Err(Error::PermissionDenied);
        }
        Ok(policy)
    }
    pub(crate) fn consume(&self, grant: &Grant) -> Result<(), Error> {
        if let Some(token) = grant.once {
            File::create_new(self.root.join(format!("used-{token}")))
                .map_err(|_| Error::PermissionDenied)?;
        }
        Ok(())
    }
}
