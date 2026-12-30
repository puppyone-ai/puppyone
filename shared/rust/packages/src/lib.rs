//! A profile selects immutable, pre-staged, single-file packages. Only a trusted
//! local installer writes the registry and artifact cache. No shell or hooks.
use po_contracts::apps::{Action, App, Error, Origin, Reply, Response, valid_id};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub id: String,
    pub origin: Origin,
    pub version: String,
    pub sha256: String,
}

impl Package {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && !matches!(self.id.as_str(), "files" | "execute")
            && (1..=64).contains(&self.version.len())
            && self
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            && (!matches!(
                self.id.as_str(),
                "cua-driver"
                    | "git"
                    | "puppyone"
                    | "puppyone-cli"
                    | "puppyone-server"
                    | "puppyone-skill"
                    | "built-in-agent"
            ) || self.origin == Origin::System)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    os: String,
    arch: String,
    packages: Vec<Package>,
}

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Receipt {
    active: Option<Package>,
    previous: Option<Package>,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let file = File::open(path).map_err(|_| Error::Unavailable)?;
    if file.metadata().map_err(|_| Error::Unavailable)?.len() > 1024 * 1024 {
        return Err(Error::VerificationFailed);
    }
    serde_json::from_reader(file).map_err(|_| Error::VerificationFailed)
}

fn digest(path: &Path) -> Result<String, Error> {
    let mut f = File::open(path).map_err(|_| Error::VerificationFailed)?;
    let mut hash = Sha256::new();
    io::copy(&mut f, &mut hash).map_err(|_| Error::VerificationFailed)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// The OS lock serializes grant consumption, verification and receipt publication.
pub struct Manager {
    root: PathBuf,
    packages: BTreeMap<String, Package>,
    _lock: File,
}

impl Manager {
    pub fn open(root: &Path) -> Result<Self, Error> {
        let lock = File::options()
            .create(true)
            .append(true)
            .open(root.join("manager.lock"))
            .map_err(|_| Error::Unavailable)?;
        lock.try_lock().map_err(|_| Error::Busy)?;
        let file = root.join("registry.json");
        if !file.try_exists().map_err(|_| Error::Unavailable)? {
            return Ok(Self {
                root: root.to_owned(),
                packages: BTreeMap::new(),
                _lock: lock,
            });
        }
        let registry: Registry = read_json(&file)?;
        if registry.os != std::env::consts::OS
            || registry.arch != std::env::consts::ARCH
            || registry.packages.len() > 512
        {
            return Err(Error::VerificationFailed);
        }
        let mut packages = BTreeMap::new();
        for p in registry.packages {
            if !p.valid() || packages.insert(p.id.clone(), p).is_some() {
                return Err(Error::VerificationFailed);
            }
        }
        Ok(Self {
            root: root.to_owned(),
            packages,
            _lock: lock,
        })
    }

    /// Optional local profile, written by the owner or the image builder.
    pub fn reconcile_profile(root: &Path) -> Result<Vec<Response>, Error> {
        let file = root.join("profile.json");
        if !file.try_exists().map_err(|_| Error::Unavailable)? {
            return Ok(vec![]);
        }
        let manager = Self::open(root)?;
        let profile: BTreeMap<String, String> = read_json(&file)?;
        manager.reconcile(&profile)
    }

    /// Local owner only. Publish a content-addressed candidate, never a command,
    /// symlink or PATH entry. Installation and Run remain separate decisions.
    pub fn register(
        &mut self,
        id: &str,
        version: &str,
        file: &Path,
        skill: Option<&Path>,
    ) -> Result<Package, Error> {
        let origin = if id == "git" {
            Origin::System
        } else {
            Origin::App
        };
        let mut pkg = Package {
            id: id.into(),
            version: version.into(),
            origin,
            sha256: "0".repeat(64),
        };
        if !pkg.valid()
            || !file.is_absolute()
            || (self.packages.len() >= 512 && !self.packages.contains_key(id))
        {
            return Err(Error::InvalidRequest);
        }
        if cfg!(windows)
            && !file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err(Error::InvalidRequest);
        }
        let fail = |_| Error::Unavailable;
        let m = fs::symlink_metadata(file).map_err(fail)?;
        if !m.is_file() || m.len() == 0 || m.len() > 512 * 1024 * 1024 {
            return Err(Error::VerificationFailed);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if m.permissions().mode() & 0o111 == 0 {
                return Err(Error::VerificationFailed);
            }
        }
        let store = self.root.join("artifacts");
        fs::create_dir_all(&store).map_err(fail)?;
        let mut staged = NamedTempFile::new_in(&store).map_err(fail)?;
        if io::copy(
            &mut File::open(file).map_err(fail)?.take(m.len() + 1),
            &mut staged,
        )
        .map_err(fail)?
            != m.len()
        {
            return Err(Error::VerificationFailed);
        }
        staged.as_file().sync_all().map_err(fail)?;
        pkg.sha256 = digest(staged.path())?;
        if self
            .packages
            .get(id)
            .is_some_and(|p| p.origin != origin || (p.version == version && p.sha256 != pkg.sha256))
        {
            return Err(Error::VersionMismatch);
        }
        let write = |path: &Path, data: &[u8]| -> Result<(), Error> {
            let mut f = NamedTempFile::new_in(&self.root).map_err(fail)?;
            f.write_all(data).map_err(fail)?;
            f.as_file().sync_all().map_err(fail)?;
            f.persist(path).map_err(|_| Error::Unavailable)?;
            Ok(())
        };
        if let Some(path) = skill {
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 32768) {
                return Err(Error::InvalidRequest);
            }
            let data = fs::read_to_string(path).map_err(fail)?;
            write(
                &self.executable(&pkg).with_extension("skill.md"),
                data.as_bytes(),
            )?;
        }
        staged
            .persist(store.join(&pkg.sha256))
            .map_err(|_| Error::Unavailable)?;
        let mut packages = self.packages.clone();
        packages.insert(id.into(), pkg.clone());
        let registry = serde_json::json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"packages":packages.values().collect::<Vec<_>>()});
        write(
            &self.root.join("registry.json"),
            registry.to_string().as_bytes(),
        )?;
        self.packages = packages;
        Ok(pkg)
    }

    pub fn catalog(&self) -> impl Iterator<Item = &Package> {
        self.packages.values()
    }

    fn package(&self, id: &str) -> Result<&Package, Error> {
        self.packages.get(id).ok_or(Error::Unavailable)
    }

    fn receipt_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("app-{id}.json"))
    }
    fn receipt(&self, id: &str) -> Result<Receipt, Error> {
        let package = self.package(id)?;
        let path = self.receipt_path(id);
        if !path.try_exists().map_err(|_| Error::Unavailable)? {
            return Ok(Receipt::default());
        }
        let receipt: Receipt = read_json(&path)?;
        for entry in receipt.active.iter().chain(&receipt.previous) {
            if !entry.valid() || entry.id != id || entry.origin != package.origin {
                return Err(Error::VerificationFailed);
            }
        }
        Ok(receipt)
    }
    fn publish(&self, id: &str, receipt: &Receipt) -> Result<(), Error> {
        let mut tmp = NamedTempFile::new_in(&self.root).map_err(|_| Error::Unavailable)?;
        serde_json::to_writer(&mut tmp, receipt).map_err(|_| Error::Unavailable)?;
        tmp.as_file().sync_all().map_err(|_| Error::Unavailable)?;
        tmp.persist(self.receipt_path(id))
            .map_err(|_| Error::Unavailable)?;
        Ok(())
    }

    fn executable(&self, package: &Package) -> PathBuf {
        self.root.join(format!(
            "bin-{}-{}{}",
            package.id,
            package.sha256,
            std::env::consts::EXE_SUFFIX
        ))
    }
    fn verified(&self, package: &Package) -> bool {
        let path = self.executable(package);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o7777 != 0o700 {
                return false;
            }
        }
        metadata.is_file() && digest(&path).as_ref() == Ok(&package.sha256)
    }
    /// Only local consumers receive paths. The remote inventory never does.
    pub fn installed_path(&self, id: &str) -> Result<PathBuf, Error> {
        let p = self.receipt(id)?.active.ok_or(Error::NotInstalled)?;
        if !self.verified(&p) {
            return Err(Error::VerificationFailed);
        }
        Ok(self.executable(&p))
    }
    pub fn inspect(&self, id: &str) -> Result<App, Error> {
        let p = self.package(id)?;
        let active = self.receipt(id)?.active;
        Ok(App {
            id: id.into(),
            enabled: true,
            callable: false,
            origin: p.origin,
            healthy: active.as_ref().is_some_and(|a| self.verified(a)),
            update_available: active.as_ref().is_some_and(|a| a != p),
            version: active.map(|a| a.version),
            latest_approved: p.version.clone(),
        })
    }

    fn stage(&self, p: &Package) -> Result<(), Error> {
        if self.verified(p) {
            return Ok(());
        }
        let mut tmp = NamedTempFile::new_in(&self.root).map_err(|_| Error::Unavailable)?;
        let input = File::open(self.root.join("artifacts").join(&p.sha256))
            .map_err(|_| Error::Unavailable)?;
        io::copy(&mut input.take(512 * 1024 * 1024 + 1), &mut tmp)
            .map_err(|_| Error::Unavailable)?;
        tmp.flush().map_err(|_| Error::Unavailable)?;
        if tmp
            .as_file()
            .metadata()
            .map_err(|_| Error::Unavailable)?
            .len()
            > 512 * 1024 * 1024
            || digest(tmp.path())? != p.sha256
        {
            return Err(Error::VerificationFailed);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o700))
                .map_err(|_| Error::Unavailable)?;
        }
        tmp.as_file().sync_all().map_err(|_| Error::Unavailable)?;
        tmp.persist(self.executable(p))
            .map_err(|_| Error::Unavailable)?;
        Ok(())
    }

    /// Agent-facing path. System installation and rollback are separate local APIs.
    pub fn change(&self, id: &str, action: Action) -> Reply {
        if self.package(id)?.origin != Origin::App {
            return Err(Error::SystemManaged);
        }
        self.apply(id, action)
    }

    fn apply(&self, id: &str, action: Action) -> Reply {
        let p = self.package(id)?;
        let mut receipt = self.receipt(id)?;
        let previous_version = receipt.active.as_ref().map(|a| a.version.clone());
        let status = match action {
            Action::Uninstall => {
                if receipt.active.is_none() {
                    return Err(Error::NotInstalled);
                }
                let old = receipt;
                receipt = Receipt::default();
                self.publish(id, &receipt)?;
                for pkg in old.active.iter().chain(&old.previous) {
                    let _ = fs::remove_file(self.executable(pkg));
                }
                "uninstalled"
            }
            Action::Install | Action::Repair | Action::Update => {
                match (&receipt.active, action) {
                    (Some(_), Action::Install) => return Err(Error::AlreadyInstalled),
                    (None, Action::Update | Action::Repair) => return Err(Error::NotInstalled),
                    (Some(a), Action::Repair) if a != p => return Err(Error::VersionMismatch),
                    (Some(a), Action::Update) if a == p && !self.verified(a) => {
                        return Err(Error::VerificationFailed);
                    }
                    _ => {}
                }
                let changed = receipt.active.as_ref() != Some(p);
                self.stage(p)?;
                if changed {
                    let stale = receipt.previous.take();
                    receipt.previous = receipt.active.replace(p.clone());
                    self.publish(id, &receipt)?;
                    if let Some(old) = stale
                        && old.sha256 != p.sha256
                        && receipt
                            .previous
                            .as_ref()
                            .is_none_or(|a| a.sha256 != old.sha256)
                    {
                        let _ = fs::remove_file(self.executable(&old));
                    }
                }
                match action {
                    Action::Install => "installed",
                    Action::Repair => "repaired",
                    _ if changed => "updated",
                    _ => "unchanged",
                }
            }
            _ => return Err(Error::InvalidRequest),
        };
        Ok(Response::Change {
            id: id.into(),
            status: status.into(),
            previous_version,
            version: receipt.active.map(|a| a.version),
        })
    }
    /// A locally selected profile pins the exact approved content, including system packages.
    pub fn reconcile(&self, profile: &BTreeMap<String, String>) -> Result<Vec<Response>, Error> {
        for (id, sha) in profile {
            if &self.package(id)?.sha256 != sha {
                return Err(Error::VersionMismatch);
            }
        }
        profile
            .keys()
            .map(|id| {
                let state = self.inspect(id)?;
                let action = if state.version.is_none() {
                    Action::Install
                } else if !state.healthy && !state.update_available {
                    Action::Repair
                } else {
                    Action::Update
                };
                self.apply(id, action)
            })
            .collect()
    }
    pub fn rollback(&self, id: &str) -> Result<(), Error> {
        let mut r = self.receipt(id)?;
        if !r.previous.as_ref().is_some_and(|p| self.verified(p)) {
            return Err(Error::VerificationFailed);
        }
        std::mem::swap(&mut r.previous, &mut r.active);
        self.publish(id, &r)
    }
}

/// A system receipt is evidence of a shipped component, never permission to launch it.
pub fn bundled_driver(bin: &Path, resources: &Path) -> Option<App> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Bundled {
        id: String,
        version: String,
        files: BTreeMap<String, String>,
    }
    let receipt: Bundled = read_json(&resources.join("cua-driver.json")).ok()?;
    let pin: serde_json::Value = serde_json::from_str(include_str!("../cua-driver.json")).ok()?;
    if receipt.id != "cua-driver" || pin["version"] != receipt.version {
        return None;
    }
    let files: &[&str] = if cfg!(windows) {
        &["cua-driver.exe", "cua-driver-uia.exe"]
    } else {
        &["cua-driver"]
    };
    let healthy = files.iter().all(|name| {
        let file = bin.join(name);
        fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
            && receipt
                .files
                .get(*name)
                .is_some_and(|sha| digest(&file).as_ref() == Ok(sha))
    });
    Some(App {
        id: receipt.id,
        enabled: true,
        callable: false,
        origin: Origin::System,
        healthy,
        update_available: false,
        version: Some(receipt.version.clone()),
        latest_approved: receipt.version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn stage(dir: &Path, version: &str, bytes: &[u8], system: bool) -> String {
        let sha = format!("{:x}", Sha256::digest(bytes));
        fs::create_dir_all(dir.join("artifacts")).unwrap();
        fs::write(dir.join("artifacts").join(&sha), bytes).unwrap();
        let registry = json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "packages":[{"id":if system {"cua-driver"} else {"tool"},"origin":if system {"system"} else {"app"},"version":version,"sha256":sha}]});
        fs::write(dir.join("registry.json"), registry.to_string()).unwrap();
        sha
    }

    #[test]
    fn verified_activation_repair_and_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        stage(root, "1", b"a", false);
        let m = Manager::open(root).unwrap();
        assert_eq!(Manager::open(root).err(), Some(Error::Busy));
        assert_eq!(m.change("tool", Action::Update), Err(Error::NotInstalled));
        m.change("tool", Action::Install).unwrap();
        let initial = m.installed_path("tool").unwrap();
        drop(m);
        let sha = stage(root, "2", b"b", false);
        let m = Manager::open(root).unwrap();
        let source = root.join("artifacts").join(&sha);
        fs::write(&source, b"wrong").unwrap();
        assert_eq!(
            m.change("tool", Action::Update),
            Err(Error::VerificationFailed)
        );
        assert_eq!(m.installed_path("tool").unwrap(), initial);
        assert_eq!(
            m.change("tool", Action::Repair),
            Err(Error::VersionMismatch)
        );
        fs::write(&source, b"b").unwrap();
        m.change("tool", Action::Update).unwrap();
        let second = m.installed_path("tool").unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"b");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&second, fs::Permissions::from_mode(0o600)).unwrap();
            assert!(!m.inspect("tool").unwrap().healthy);
            m.change("tool", Action::Repair).unwrap();
            assert!(m.inspect("tool").unwrap().healthy);
        }
        fs::write(&second, b"corrupt").unwrap();
        assert!(!m.inspect("tool").unwrap().healthy);
        m.change("tool", Action::Repair).unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"b");
        m.rollback("tool").unwrap();
        assert_eq!(m.installed_path("tool").unwrap(), initial);
        m.change("tool", Action::Uninstall).unwrap();
        assert!(!initial.exists() && !second.exists());
        assert_eq!(m.inspect("tool").unwrap().version, None);
    }

    #[test]
    fn profile_pins_system_content_and_remote_writes_never_change_it() {
        let tmp = tempfile::tempdir().unwrap();
        let sha = stage(tmp.path(), "1", b"system", true);
        let m = Manager::open(tmp.path()).unwrap();
        let mut profile = BTreeMap::from([("cua-driver".to_owned(), "bad".into())]);
        assert_eq!(m.reconcile(&profile), Err(Error::VersionMismatch));
        profile.insert("cua-driver".into(), sha);
        m.reconcile(&profile).unwrap();
        assert!(
            matches!(&m.reconcile(&profile).unwrap()[0],Response::Change{status,..} if status=="unchanged")
        );
        for op in [
            Action::Install,
            Action::Update,
            Action::Repair,
            Action::Uninstall,
        ] {
            assert_eq!(m.change("cua-driver", op), Err(Error::SystemManaged));
        }
        assert!(m.inspect("cua-driver").unwrap().healthy);
    }

    #[test]
    fn invalid_registry_fails_before_any_file_installation() {
        let tmp = tempfile::tempdir().unwrap();
        stage(tmp.path(), "1", b"a", false);
        let file = tmp.path().join("registry.json");
        let data = fs::read_to_string(&file).unwrap();
        for input in [
            data.replace("tool", "../bin"),
            data.replace("tool", "cua-driver"),
            data.replace(std::env::consts::ARCH, "wrong"),
        ] {
            fs::write(&file, input).unwrap();
            assert_eq!(
                Manager::open(tmp.path()).err(),
                Some(Error::VerificationFailed)
            );
        }
    }
}
