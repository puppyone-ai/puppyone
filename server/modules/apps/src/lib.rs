//! Only the trusted local owner installs a registry or edits grants.
mod files;
use po_contracts::apps::{
    Action, App, Error, Invocation, Origin, Reply, Request, Response, valid_id,
};
use po_packages::Manager;
use po_server_ports::apps::Apps;
use po_server_ports::apps::{Entry, Prepared};
use serde::Deserialize;
use std::fs;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    caller: String,
    operation: Option<String>,
    root: Option<PathBuf>,
    workdir: Option<PathBuf>,
    #[serde(default)]
    env: Vec<String>,
    #[serde(default)]
    detach: bool,
    id: String,
    action: Action,
    once: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    #[serde(default)]
    account: Uuid,
    #[serde(default)]
    device: Uuid,
    grants: Vec<Grant>,
}
#[derive(Clone)]
struct Server {
    root: PathBuf,
    account: Uuid,
    device: Uuid,
}

pub fn service(dir: &Path, account: &str, device: &str) -> Option<Arc<dyn Apps>> {
    if account == "local" && device == "local" {
        return Some(Arc::new(Server {
            root: dir.join("apps"),
            account: Uuid::nil(),
            device: Uuid::nil(),
        }));
    }
    let s = Server {
        root: dir.join("apps"),
        account: account.parse().ok()?,
        device: device.parse().ok()?,
    };
    if s.account.is_nil() || s.device.is_nil() {
        return None;
    }
    s.policy().ok()?;
    Some(Arc::new(s))
}
impl Server {
    fn policy(&self) -> Result<Policy, Error> {
        self.read_policy(None)
    }
    fn read_policy(&self, installed: Option<&Manager>) -> Result<Policy, Error> {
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
        [op, id, version, file, rest @ ..] if op == "register" && rest.len() <= 1 => {
            fs::create_dir_all(&root).map_err(|_| Error::Unavailable)?;
            let mut manager = Manager::open(&root)?;
            let pkg =
                manager.register(id, version, Path::new(file), rest.first().map(Path::new))?;
            Ok(serde_json::json!(pkg))
        }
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

impl Server {
    fn disabled(&self, id: &str) -> PathBuf {
        self.root.join(format!("disabled-{id}"))
    }
    fn enabled(&self, id: &str) -> bool {
        matches!(self.disabled(id).try_exists(), Ok(false))
    }
    fn unused(&self, g: &Grant) -> bool {
        g.once
            .is_none_or(|t| matches!(self.root.join(format!("used-{t}")).try_exists(), Ok(false)))
    }
    fn inspect(&self, manager: &Manager, p: &Policy, caller: &str, id: &str) -> Result<App, Error> {
        let mut state = match id {
            "execute" | "files" => {
                let v = env!("CARGO_PKG_VERSION").to_owned();
                App {
                    id: id.into(),
                    origin: Origin::System,
                    version: Some(v.clone()),
                    latest_approved: v,
                    healthy: true,
                    update_available: false,
                    enabled: true,
                    callable: false,
                }
            }
            "cua-driver" if let Some(driver) = bundled_driver() => driver,
            "cua-driver" => {
                let mut state = manager.inspect(id)?;
                // A profile cannot stand in for the signed desktop bundle.
                state.healthy = false;
                state
            }
            _ => manager.inspect(id)?,
        };
        state.enabled = self.enabled(id);
        state.callable = state.enabled
            && state.healthy
            && state.version.is_some()
            && p.grants.iter().any(|g| {
                g.id == id && g.caller == caller && g.action == Action::Run && self.unused(g)
            });
        Ok(state)
    }
    fn guide(&self, manager: &Manager, id: &str, version: &str) -> Result<String, Error> {
        let guide = match id {
            "execute" => include_str!("../../../../headless-apps/execute/SKILL.md"),
            "files" => include_str!("../../../../headless-apps/files/SKILL.md"),
            "cua-driver" => include_str!("../../../../headless-apps/cua-driver/SKILL.md"),
            _ => {
                let entry = manager.installed_path(id)?;
                let path = entry.with_extension("skill.md");
                if !path.try_exists().map_err(|_| Error::Unavailable)? {
                    return Ok(format!(
                        "{id} {version}: no bundled guide. If authorized, pass --help to the native CLI."
                    ));
                }
                if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 32768) {
                    return Err(Error::VerificationFailed);
                }
                return fs::read_to_string(path).map_err(|_| Error::VerificationFailed);
            }
        };
        Ok(guide.into())
    }
}

impl Apps for Server {
    fn job_scope(&self) -> Option<String> {
        Some(format!("{}/{}", self.account, self.device))
    }
    fn handle(&self, caller: &str, request: Request) -> Reply {
        if !request.valid() {
            return Err(Error::InvalidRequest);
        }
        if caller == "local" && self.account.is_nil() {
            fs::create_dir_all(&self.root).map_err(|_| Error::Unavailable)?;
        }
        let manager = Manager::open(&self.root)?;
        let policy = self.read_policy(Some(&manager))?;
        let allowed = |id: &str| {
            policy.grants.iter().find(|g| {
                g.caller == caller && g.id == id && g.action == request.action && self.unused(g)
            })
        };
        if matches!(request.action, Action::List | Action::Search) {
            let mut rows = vec![];
            let search = request.action == Action::Search;
            let query = request.id.unwrap_or_default().to_ascii_lowercase();
            let mut visible = false;
            let mut ids = manager
                .catalog()
                .map(|p| p.id.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            ids.extend(["execute", "files"]);
            if allowed("cua-driver").is_some() && bundled_driver().is_some() {
                ids.insert("cua-driver");
            }
            for id in ids {
                let Some(grant) = allowed(id) else { continue };
                visible = true;
                if !id.contains(&query) {
                    continue;
                }
                if self.consume(grant).is_err() {
                    continue;
                }
                let row = self.inspect(&manager, &policy, caller, id)?;
                if search || row.version.is_some() {
                    rows.push(row)
                }
            }
            return if visible {
                Ok(Response::List(rows))
            } else {
                Err(Error::PermissionDenied)
            };
        }
        let id = request.id.ok_or(Error::InvalidRequest)?;
        let grant = allowed(&id).ok_or(Error::PermissionDenied)?;
        self.consume(grant)?;
        match request.action {
            Action::Inspect => self
                .inspect(&manager, &policy, caller, &id)
                .map(Response::Inspect),
            Action::Enable | Action::Disable => {
                let app = self.inspect(&manager, &policy, caller, &id)?;
                if app.version.is_none() {
                    return Err(Error::NotInstalled);
                }
                if request.action == Action::Disable {
                    if app.enabled {
                        File::create_new(self.disabled(&id)).map_err(|_| Error::Unavailable)?;
                    }
                } else if !app.enabled {
                    fs::remove_file(self.disabled(&id)).map_err(|_| Error::Unavailable)?;
                }
                self.inspect(&manager, &policy, caller, &id)
                    .map(Response::Inspect)
            }
            Action::Skill | Action::Describe => {
                let state = self.inspect(&manager, &policy, caller, &id)?;
                let version = state.version.ok_or(Error::NotInstalled)?;
                if !state.healthy {
                    return Err(Error::VerificationFailed);
                }
                if request.action == Action::Skill {
                    let skill = self.guide(&manager, &id, &version)?;
                    Ok(Response::Guide { id, version, skill })
                } else {
                    let ops: &[&str] = match id.as_str() {
                        "files" => files::OPS,
                        "execute" => &["command"],
                        _ => &[],
                    };
                    Ok(Response::Description {
                        id,
                        version,
                        operations: ops.iter().map(|s| s.to_string()).collect(),
                    })
                }
            }
            _ if matches!(id.as_str(), "execute" | "files" | "cua-driver" | "git") => {
                Err(Error::SystemManaged)
            }
            action => manager.change(&id, action),
        }
    }
    fn prepare(&self, caller: &str, req: &Invocation) -> Result<Prepared, Error> {
        if !req.valid() {
            return Err(Error::InvalidRequest);
        }
        let policy = self.policy()?;
        let id = req.id.as_str();
        let op = if id == "files" {
            files::operation(req)
        } else {
            None
        };
        let grant = policy
            .grants
            .iter()
            .find(|g| {
                g.caller == caller
                    && g.id == id
                    && g.action == Action::Run
                    && g.operation.as_deref() == op
                    && self.unused(g)
            })
            .ok_or(Error::PermissionDenied)?;
        if (req.detach && (!grant.detach || caller.starts_with("chat/")))
            || ((req.tty || req.detach) && matches!(id, "files" | "cua-driver"))
        {
            return Err(Error::UnsupportedOperation);
        }
        if req.env.keys().any(|k| !grant.env.contains(k)) {
            return Err(Error::PermissionDenied);
        }
        if !self.enabled(id) {
            return Err(Error::AppDisabled);
        }
        let manager = Manager::open(&self.root)?;
        let mut cwd = self.root.join("work");
        if let Some(dir) = &req.workdir {
            let base = grant
                .workdir
                .as_ref()
                .ok_or(Error::PermissionDenied)?
                .canonicalize()
                .map_err(|_| Error::PermissionDenied)?;
            let requested = Path::new(dir);
            cwd = requested
                .canonicalize()
                .map_err(|_| Error::PermissionDenied)?;
            if !requested.is_absolute() || !cwd.starts_with(&base) || !cwd.is_dir() || id == "files"
            {
                return Err(Error::PermissionDenied);
            }
        } else {
            fs::create_dir_all(&cwd).map_err(|_| Error::Unavailable)?;
        }
        let entry = match id {
            "execute" => match req.args.as_slice() {
                [script] if !script.trim().is_empty() => Entry::Shell(script.clone()),
                _ => return Err(Error::InvalidRequest),
            },
            "files" => {
                let root = grant
                    .root
                    .as_ref()
                    .ok_or(Error::PermissionDenied)?
                    .canonicalize()
                    .map_err(|_| Error::PermissionDenied)?;
                let state = self
                    .root
                    .canonicalize()
                    .map_err(|_| Error::PermissionDenied)?;
                if root.starts_with(&state) || state.starts_with(&root) {
                    return Err(Error::PermissionDenied);
                }
                files::prepare(req, &root)?
            }
            "cua-driver" => {
                let driver = bundled_driver().ok_or(Error::NotInstalled)?;
                if !driver.healthy {
                    return Err(Error::VerificationFailed);
                }
                if !matches!(
                    req.args.first().map(String::as_str),
                    Some("call" | "describe" | "--help" | "--version")
                ) {
                    return Err(Error::UnsupportedOperation);
                }
                Entry::Native(
                    std::env::current_exe()
                        .map_err(|_| Error::Unavailable)?
                        .with_file_name(format!("cua-driver{}", std::env::consts::EXE_SUFFIX)),
                )
            }
            _ => Entry::Native(manager.installed_path(id)?),
        };
        self.consume(grant)?;
        let (server, grant) = (self.clone(), grant.clone());
        let current = Box::new(move || {
            server.enabled(&grant.id) && server.policy().is_ok_and(|p| p.grants.contains(&grant))
        });
        Ok(Prepared {
            entry,
            cwd,
            current,
        })
    }
}
