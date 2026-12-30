use super::*;
use core::prelude::v1::test;
use std::sync::Mutex;

#[derive(Default)]
struct Recorded(Mutex<Vec<Vec<String>>>);
impl Limactl for Recorded {
    fn run(&self, args: &[&str], _: Duration) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(args.iter().map(|a| a.to_string()).collect());
        Ok(())
    }
}

#[test]
fn a_workspace_registers_once_and_survives_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("Field Notes");
    let mut registry = Registry::open(dir.path());
    let first = registry
        .register(&workspace, Some("  Lab  "), Engine::Lima, true)
        .unwrap();
    assert_eq!(first.name, "Lab");
    assert_eq!(first.status, Status::Running);
    assert!(first.instance_name.starts_with("p1-"));
    assert_eq!(first.instance_name.len(), 13);
    let again = registry
        .register(
            Path::new(&format!("{}/", workspace.display())),
            None,
            Engine::Managed,
            false,
        )
        .unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(again.name, "Lab");
    assert_eq!(again.engine, Engine::Lima);
    assert_eq!(again.status, Status::Asleep);
    let reopened = Registry::open(dir.path());
    assert_eq!(reopened.computers().len(), 1);
    assert_eq!(
        reopened
            .for_path(&workspace.to_string_lossy())
            .map(|c| c.id.clone()),
        Some(first.id)
    );
}

#[test]
fn a_stored_registry_is_read_forgivingly() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("registry.v1.json"),
        serde_json::json!({"version": 1, "computers": [
            {"id": "a", "workspacePath": "/w/one", "status": "provisioning",
             "engine": "lima", "desktopReady": true, "vncPort": 5901},
            {"id": "b", "workspacePath": "/w/one", "status": "running"},
            {"id": "c", "workspacePath": "/w/two", "status": "weird", "engine": "x",
             "vncPort": 70000},
            {"workspacePath": "/w/three"},
            "nonsense"
        ]})
        .to_string(),
    )
    .unwrap();
    let registry = Registry::open(dir.path());
    let computers = registry.computers();
    assert_eq!(computers.len(), 2);
    let one = &computers[0];
    assert_eq!((one.id.as_str(), one.name.as_str()), ("a", "one"));
    assert_eq!(one.status, Status::Asleep);
    assert!(one.desktop_ready);
    assert_eq!(one.vnc_port, Some(5901));
    let two = &computers[1];
    assert_eq!(
        (two.status, two.engine, two.vnc_port),
        (Status::Asleep, Engine::Managed, None)
    );
    assert_eq!(two.instance_name, "p1-c");
    assert!(
        Registry::open(&dir.path().join("missing"))
            .computers()
            .is_empty()
    );
}

#[test]
fn the_desktop_config_mounts_the_workspace_and_forwards_its_screen() {
    let config = lima_config(Path::new("/Users/me/My \"Notes\""), 50123);
    assert!(config.contains(r#"  - location: "/Users/me/My \"Notes\"""#));
    assert!(config.contains(r#"    mountPoint: "/workspace""#));
    assert!(config.contains("    hostPort: 50123"));
    assert!(config.contains(r#"    hostIP: "127.0.0.1""#));
    assert!(config.contains("  - guestIP: 0.0.0.0\n    proto: any\n    ignore: true"));
    assert!(config.contains("template:_images/ubuntu-24.04"));
    assert!(!config.contains("template:_default/mounts"));
    assert!(config.contains("loadDotSSHPubKeys: false"));
    assert!(config.contains("User={{.User}}"));
    assert!(config.contains("PuppyOne desktop RFB greeting"));
    assert!(config.contains("x11vnc -display :99 -localhost"));
    #[cfg(target_os = "macos")]
    assert!(config.starts_with("vmType: \"vz\"\nmountType: \"virtiofs\""));
}

#[test]
fn limactl_starts_provisions_and_stops_only_a_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let limactl = Recorded::default();
    let mut registry = Registry::open(dir.path());
    let record = registry
        .register(&dir.path().join("w"), None, Engine::Lima, true)
        .unwrap();
    stop(&limactl, &record);
    assert!(limactl.0.lock().unwrap().is_empty());
    provision(&limactl, &record, 50200, dir.path()).unwrap();
    let config = dir
        .path()
        .join("instances")
        .join(&record.id)
        .join("lima.yaml");
    assert!(
        std::fs::read_to_string(&config)
            .unwrap()
            .contains("hostPort: 50200")
    );
    let ready = registry
        .update(&record.id, |r| r.desktop_ready = true)
        .unwrap()
        .unwrap();
    start(&limactl, &ready).unwrap();
    stop(&limactl, &ready);
    let calls = limactl.0.lock().unwrap().clone();
    let name = &record.instance_name;
    assert_eq!(
        calls,
        [
            vec![
                "start".to_owned(),
                "--tty=false".into(),
                "--timeout=20m".into(),
                format!("--name={name}"),
                config.to_string_lossy().into_owned()
            ],
            vec![
                "start".into(),
                "--tty=false".into(),
                "--timeout=4m".into(),
                name.clone()
            ],
            vec!["stop".into(), name.clone()],
        ]
    );
    assert_eq!(
        registry.remove(&record.id).unwrap().map(|r| r.id),
        Some(record.id)
    );
    assert!(Registry::open(dir.path()).computers().is_empty());
}

#[test]
fn paths_compare_without_their_trailing_separator() {
    assert_eq!(normalize_path(" /a/b/ "), "/a/b");
    assert_eq!(normalize_path("/"), "/");
    assert_eq!(normalize_path(""), "");
    assert_eq!(failure_detail(&"x".repeat(300)).len(), 240);
}

#[test]
fn availability_is_explicit_on_every_os() {
    let avail = availability();
    #[cfg(target_os = "windows")]
    assert!(!avail.is_available());
    #[cfg(not(target_os = "windows"))]
    let _ = avail;
}

#[test]
fn guest_server_requires_its_own_identity_and_never_puts_the_code_in_arguments() {
    struct Private(Recorded);
    impl Limactl for Private {
        fn run(&self, args: &[&str], timeout: Duration) -> Result<(), String> {
            self.0.run(args, timeout)
        }
        fn run_private(
            &self,
            args: &[&str],
            input: &[u8],
            timeout: Duration,
        ) -> Result<(), String> {
            assert_eq!(input, b"lima.TTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTT");
            self.0.run(args, timeout)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("linux-server");
    std::fs::write(&binary, b"fixture").unwrap();
    let mut registry = Registry::open(dir.path());
    let mut vm = registry
        .register(&dir.path().join("w"), None, Engine::Lima, true)
        .unwrap();
    vm.desktop_ready = true;
    vm.status = Status::Running;
    let runner = Private(Recorded::default());
    let install = |vm: &Record, api| {
        install_guest_server(
            &runner,
            vm,
            &binary,
            api,
            b"lima.TTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTT",
        )
    };
    let api = "https://example.invalid/api/v1";
    assert!(install(&vm, "https://bad.invalid/\nInjected").is_err());
    assert!(install_guest_server(&runner, &vm, &binary, api, &[b'C'; 43]).is_err());
    install(&vm, api).unwrap();
    vm.status = Status::Asleep;
    assert!(install(&vm, api).is_err());
    let calls = runner.0.0.lock().unwrap();
    assert_eq!(calls.len(), 2);
    let command = calls[1].join(" ");
    assert!(command.contains("--records local"));
    assert!(command.contains("--share /workspace"));
    assert!(command.contains("mountpoint -q /workspace"));
    assert!(!command.contains("lima.TTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTT"));
}

/// Run explicitly with an empty, short LIMA_HOME. Downloads Ubuntu and
/// desktop packages. A separate home keeps the user's instances untouched.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires Lima with VZ, networking and a disposable LIMA_HOME"]
fn lima_real_desktop_cold_start() {
    use std::io::Read;
    use std::net::TcpStream;

    let home = PathBuf::from(std::env::var_os("LIMA_HOME").expect("set an empty LIMA_HOME"));
    assert!(home.is_absolute() && home.read_dir().unwrap().next().is_none());
    let lima = LimactlAt(imp::detect_runtime().limactl.expect("install Lima"));
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("Field Notes");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::write(workspace.join("probe"), "from-host").unwrap();
    let mut registry = Registry::open(dir.path());
    let mut vm = registry
        .register(&workspace, None, Engine::Lima, true)
        .unwrap();
    let port = free_port().unwrap();
    let name = vm.instance_name.clone();
    let verify = || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut greeting = [0; 12];
        stream.read_exact(&mut greeting).unwrap();
        assert!(greeting.starts_with(b"RFB 003."));
        lima.run(
            &[
                "shell",
                "--tty=false",
                "--workdir=/",
                "--",
                &name,
                "sh",
                "-ec",
                r#"test "$(cat /workspace/probe)" = from-host
                 test "$(findmnt -rn -t virtiofs -o TARGET)" = /workspace
                 printf from-guest > /workspace/reply"#,
            ],
            Duration::from_secs(45),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(workspace.join("reply")).unwrap(),
            b"from-guest"
        );
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        provision(&lima, &vm, port, dir.path()).unwrap();
        vm.desktop_ready = true;
        verify();
        stop(&lima, &vm);
        start(&lima, &vm).unwrap();
        verify();
    }));
    // This name was generated by this test in an empty LIMA_HOME.
    let cleanup = lima.run(&["delete", "--force", &name], Duration::from_secs(120));
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
    cleanup.unwrap();
}
