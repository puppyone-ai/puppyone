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
