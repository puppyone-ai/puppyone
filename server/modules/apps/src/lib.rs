//! Only the trusted local owner installs a registry or edits grants.
use po_contracts::apps::{Action, App, Error, Reply, Request, Response, valid_id};
use po_packages::Manager;
use po_server_ports::apps::Apps;
use serde::Deserialize;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    caller: Uuid,
    id: String,
    action: Action,
    once: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    account: Uuid,
    device: Uuid,
    grants: Vec<Grant>,
}
struct Server {
    root: PathBuf,
    account: Uuid,
    device: Uuid,
}

pub fn service(dir: &Path, account: &str, device: &str) -> Option<Arc<dyn Apps>> {
    let s = Server {
        root: dir.join("apps"),
        account: account.parse().ok()?,
        device: device.parse().ok()?,
    };
    s.policy().ok()?;
    Some(Arc::new(s))
}
impl Server {
    fn policy(&self) -> Result<Policy, Error> {
        let f = File::open(self.root.join("policy.json")).map_err(|_| Error::PermissionDenied)?;
        if f.metadata().map_err(|_| Error::PermissionDenied)?.len() > 1024 * 1024 {
            return Err(Error::PermissionDenied);
        }
        let policy: Policy = serde_json::from_reader(f).map_err(|_| Error::PermissionDenied)?;
        if policy.account != self.account
            || policy.device != self.device
            || policy.grants.is_empty()
            || policy.grants.iter().any(|g| !valid_id(&g.id))
        {
            return Err(Error::PermissionDenied);
        }
        Ok(policy)
    }
    fn consume(&self, grant: &Grant) -> Result<(), Error> {
        if let Some(token) = grant.once {
            File::create_new(self.root.join(format!("used-{token}")))
                .map_err(|_| Error::PermissionDenied)?;
        }
        Ok(())
    }
}

fn bundled_driver() -> Option<App> {
    let executable = std::env::current_exe().ok()?;
    let bin = executable.parent()?;
    let resources = if cfg!(target_os = "macos") {
        bin.parent()?.join("Resources")
    } else {
        bin.join("resources")
    };
    po_packages::bundled_driver(bin, &resources)
}

pub fn reconcile(dir: &Path) -> Result<Vec<Response>, Error> {
    Manager::reconcile_profile(&dir.join("apps"))
}

pub fn local(dir: &Path, args: &[String]) -> Result<serde_json::Value, Error> {
    let root = dir.join("apps");
    match args {
        [op] if op == "reconcile" => Ok(serde_json::json!(reconcile(dir)?)),
        [op, id] if op == "path" && valid_id(id) => {
            Ok(serde_json::json!(Manager::open(&root)?.installed_path(id)?))
        }
        [op, id] if op == "rollback" && valid_id(id) => {
            let manager = Manager::open(&root)?;
            manager.rollback(id)?;
            Ok(serde_json::json!(manager.inspect(id)?))
        }
        _ => Err(Error::InvalidRequest),
    }
}

impl Apps for Server {
    fn handle(&self, caller: &str, request: Request) -> Reply {
        if !request.valid() {
            return Err(Error::InvalidRequest);
        }
        let caller = Uuid::parse_str(caller).map_err(|_| Error::PermissionDenied)?;
        let manager = Manager::open(&self.root)?;
        let policy = self.policy()?;
        let allowed = |id: &str| {
            policy
                .grants
                .iter()
                .find(|g| g.caller == caller && g.id == id && g.action == request.action)
        };
        let Some(id) = request.id else {
            let mut rows = Vec::new();
            let mut visible = false;
            // Each grant controls a single row. An expired one-shot for one
            // package must not suppress other independently authorized rows.
            let can_list = |id| allowed(id).is_some_and(|g| self.consume(g).is_ok());
            let show_driver = can_list("cua-driver");
            if show_driver && let Some(driver) = bundled_driver() {
                rows.push(driver);
                visible = true;
            }
            let bundled = !rows.is_empty();
            for p in manager.catalog() {
                let granted = if p.id == "cua-driver" {
                    show_driver && !bundled
                } else {
                    can_list(&p.id)
                };
                if granted {
                    visible = true;
                    let state = manager.inspect(&p.id)?;
                    if state.version.is_some() {
                        rows.push(state)
                    }
                }
            }
            return if visible {
                Ok(Response::List(rows))
            } else {
                Err(Error::PermissionDenied)
            };
        };
        self.consume(allowed(&id).ok_or(Error::PermissionDenied)?)?;
        if id == "cua-driver" {
            if request.action.writes() {
                return Err(Error::SystemManaged);
            }
            if let Some(driver) = bundled_driver() {
                return Ok(Response::Inspect(driver));
            }
        }
        match request.action {
            Action::Inspect => manager.inspect(&id).map(Response::Inspect),
            action => manager.change(&id, action),
        }
    }
}
