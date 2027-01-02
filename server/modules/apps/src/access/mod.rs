//! A source direction and a specific App grant must both permit a call.
//! The source always comes from the authenticated channel, never the payload.
mod provisioned;
mod store;
use super::*;
use po_contracts::apps::access::{Decision, Direction, Edit, Rule, State};
use po_platform::platform::fs as private;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
const DENIED: Error = Error::PermissionDenied;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |t| t.as_secs())
}
fn source(caller: &str) -> Result<(Uuid, bool), Error> {
    let id = caller.strip_prefix("chat/").unwrap_or(caller);
    let uuid = Uuid::parse_str(id).map_err(|_| DENIED)?;
    if uuid.is_nil() || uuid.to_string() != id {
        return Err(DENIED);
    }
    Ok((uuid, id != caller))
}
pub(super) fn fingerprint(req: &Invocation) -> Result<String, Error> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(req).map_err(|_| Error::InvalidRequest)?)
    ))
}
fn direction(state: &State, source: Uuid) -> Direction {
    state.computers.get(&source).copied().unwrap_or_default()
}

impl Server {
    pub(super) fn may_control(&self, caller: &str) -> bool {
        let Ok((source, false)) = source(caller) else {
            return false;
        };
        source != self.device
            && self.policy().is_ok()
            && self
                .load_access()
                .is_ok_and(|s| direction(&s, source) == Direction::Apps)
    }

    /// Overlay local owner decisions on administrator-provisioned grants.
    /// Never generate a grant for a raw shell, PTY or Files service endpoint.
    pub(super) fn apply_access(
        &self,
        policy: &mut Policy,
        caller: &str,
        action: Action,
        fingerprint: Option<&str>,
    ) -> Result<Option<Grant>, Error> {
        if self.account.is_nil() {
            return if caller == "local" {
                Ok(None)
            } else {
                Err(DENIED)
            };
        }
        let (source, chat) = source(caller)?;
        let state = self.load_access()?;
        let mode = direction(&state, source);
        if source == self.device || mode == Direction::Block {
            return Err(DENIED);
        }
        if mode == Direction::Ask {
            policy.grants.clear();
        }
        let mut catalog = None;
        for rule in state
            .rules
            .iter()
            .filter(|r| r.source == source && r.chat == chat)
        {
            let id = rule.app.as_deref().unwrap_or("");
            if rule.decision == Decision::Deny {
                policy.grants.retain(|g| {
                    !(g.caller == caller
                        && g.action == rule.action
                        && (rule.app.is_none() || g.id == id)
                        && g.operation == rule.operation)
                });
                continue;
            }
            if !matches!(rule.decision, Decision::Once | Decision::Always)
                || (mode == Direction::Ask && rule.decision != Decision::Once)
                || (rule.decision == Decision::Once
                    && rule.action == Action::Run
                    && action == Action::Run
                    && rule.fingerprint.as_deref() != fingerprint)
            {
                continue;
            }
            let grant = Grant {
                caller: caller.into(),
                operation: rule.operation.clone(),
                root: rule.root.clone(),
                workdir: None,
                env: vec![],
                detach: false,
                id: id.into(),
                action: rule.action,
                once: (rule.decision == Decision::Once).then_some(rule.key),
            };
            if rule.action == Action::List && action == Action::List && self.unused(&grant) {
                catalog = Some(grant);
            } else if rule.app.is_some() {
                policy.grants.push(grant);
            }
        }
        Ok(catalog)
    }

    /// Store a bounded, deduplicated permission request. No arguments, input,
    /// environment or executable paths are saved. Approval never starts a job.
    pub(super) fn missing(
        &self,
        manager: &Manager,
        caller: &str,
        app: Option<&str>,
        action: Action,
        op: Option<&str>,
        fingerprint: Option<String>,
    ) -> Error {
        if self.account.is_nil()
            || !matches!(
                action,
                Action::Run | Action::List | Action::Inspect | Action::Skill | Action::Describe
            )
        {
            return DENIED;
        }
        let Ok((source, chat)) = source(caller) else {
            return DENIED;
        };
        if let Some(id) = app {
            if !self.enabled(id) {
                return DENIED;
            }
            if !matches!(id, "files" | "execute")
                && !(id == "cua-driver" && bundled_driver().is_some())
                && manager.installed_path(id).is_err()
            {
                return DENIED;
            }
        }
        let Ok(_guard) = self.lock_access() else {
            return DENIED;
        };
        let Ok(mut s) = self.load_access() else {
            return DENIED;
        };
        if !s.requests || direction(&s, source) == Direction::Block || source == self.device {
            return DENIED;
        }
        self.remove_spent(&mut s);
        for rule in &s.rules {
            if rule.source == source
                && rule.chat == chat
                && rule.app.as_deref() == app
                && rule.action == action
                && rule.operation.as_deref() == op
            {
                match rule.decision {
                    Decision::Deny => return DENIED,
                    Decision::Pending if rule.fingerprint == fingerprint => {
                        return Error::ApprovalRequired;
                    }
                    Decision::Always if direction(&s, source) == Direction::Ask => continue,
                    _ => return DENIED,
                }
            }
        }
        if s.rules.len() >= 256
            || s.rules
                .iter()
                .filter(|r| r.source == source && r.decision == Decision::Pending)
                .count()
                >= 16
        {
            return DENIED;
        }
        s.rules.push(Rule {
            key: Uuid::new_v4(),
            source,
            chat,
            app: app.map(str::to_owned),
            action,
            operation: op.map(str::to_owned),
            root: None,
            decision: Decision::Pending,
            expires: Some(now().saturating_add(600)),
            fingerprint,
        });
        if self.save_access(&mut s).is_ok() {
            Error::ApprovalRequired
        } else {
            DENIED
        }
    }
}
