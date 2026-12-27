use super::*;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn pins_reject_paths_empty_oversize_and_unbounded_counts() {
    let key = digest(b"sample");
    for bad in [
        "".into(),
        "../sdk 256".into(),
        format!("{key} 0"),
        format!("{key} {}", PART + 1),
        format!("{key} 1\n").repeat(33),
    ] {
        assert!(parse_parts(&bad).is_err());
    }
    assert_eq!(
        parse_parts(&format!("{key} 42\n")).unwrap(),
        vec![(key, 42)]
    );
}

fn fixture(extra: Option<tar::EntryType>) -> (tempfile::TempDir, Sdk, Vec<PathBuf>) {
    let root = tempfile::tempdir().unwrap();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut entry = |name: &str, bytes: &[u8], kind: tar::EntryType| {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_entry_type(kind);
        header.set_cksum();
        tar.append_data(&mut header, name, bytes).unwrap();
    };
    entry("rustc.txt", b"tester", tar::EntryType::Regular);
    entry(
        "externs.txt",
        b"puppyone_ui=a\npo_ui_templates=b\ngpui_kit=c\npuppyone_desktop=d\n",
        tar::EntryType::Regular,
    );
    for name in ["a", "b", "c", "d"] {
        entry(name, b"ok", tar::EntryType::Regular);
    }
    if let Some(kind) = extra {
        entry("another", b"", kind);
    }
    let data = tar.into_inner().unwrap().finish().unwrap();
    let mut parts = vec![];
    let mut files = vec![];
    for bytes in data.chunks(data.len().div_ceil(2)) {
        let sha = digest(bytes);
        let path = root.path().join(&sha);
        fs::write(&path, bytes).unwrap();
        files.push(path);
        parts.push((sha, bytes.len() as u64));
    }
    let sdk = Sdk {
        resources: root.path().into(),
        compiler: b"tester".to_vec(),
        digest: digest(&data),
        parts,
        channel: Channel::Stable,
    };
    (root, sdk, files)
}

#[test]
fn activation_is_atomic_recoverable_and_versioned() {
    let (dir, mut sdk, files) = fixture(None);
    let cache = dir.path();
    let cancel = AtomicBool::new(false);
    assert!(sdk.local(cache, &cancel).is_err());
    let real = sdk.digest.clone();
    sdk.digest = digest(b"other version");
    assert!(sdk.unpack(cache, files.clone(), &cancel).is_err());
    assert!(!sdk.directory(cache).exists());
    sdk.digest = real;
    assert!(
        sdk.unpack(cache, files.clone(), &AtomicBool::new(true))
            .is_err()
    );
    assert!(!sdk.directory(cache).exists());
    let kit = sdk.unpack(cache, files.clone(), &cancel).unwrap();
    assert_eq!(sdk.local(cache, &cancel).unwrap(), kit);
    fs::remove_file(kit.join("d")).unwrap();
    assert!(sdk.local(cache, &cancel).is_err());
    sdk.unpack(cache, files, &cancel).unwrap();
    assert!(sdk.valid(&kit));
    sdk.digest = digest(b"upgrade");
    assert!(sdk.local(cache, &cancel).is_err());
    assert!(sdk.valid(&kit));
}

#[test]
fn archive_rejects_links_even_with_matching_digest() {
    let (dir, sdk, files) = fixture(Some(tar::EntryType::Symlink));
    assert!(
        sdk.unpack(dir.path(), files, &AtomicBool::new(false))
            .is_err()
    );
    assert!(!sdk.directory(dir.path()).exists());
}

#[test]
fn retries_only_reuse_verified_chunks() {
    let (_dir, sdk, files) = fixture(None);
    let (sha, n) = &sdk.parts[0];
    assert!(verified(&files[0], sha, *n));
    fs::write(&files[0], vec![0; *n as usize]).unwrap();
    assert!(!verified(&files[0], sha, *n));
    assert!(!verified(&files[1], sha, *n));
    assert!(verified(&files[1], &sdk.parts[1].0, sdk.parts[1].1));
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "network smoke against the signed macOS 0.6.2 SDK, requires Rust 1.97.1"]
fn live_creative_sdk() {
    let root = PathBuf::from(std::env::var_os("PUPPYONE_SDK_SMOKE").unwrap());
    let sdk = Sdk::read(root.join("resources"), Channel::Stable).unwrap();
    assert_eq!(
        sdk.digest,
        "331b17967ea0718db61414ded418a1062a41d857f813e7e42dc7ded0e71618df"
    );
    let cancel = AtomicBool::new(false);
    let cache = root.join("cache");
    assert!(
        !sdk.needs(&cache, &cancel).unwrap().rust,
        "smoke must use existing Rust"
    );
    let kit = sdk
        .prepare(&cache, &cancel, |p| match p {
            Progress::Download(n, _) if n % PART != 0 => (),
            _ => println!("{p:?}"),
        })
        .unwrap();
    assert!(!sdk.needs(&cache, &cancel).unwrap().missing());
    assert_eq!(sdk.local(&cache, &cancel).unwrap(), kit);
    let stage = tempfile::tempdir_in(&cache).unwrap();
    fs::write(
        stage.path().join("entry.rs"),
        r#"
        use po_ui_templates::{native::GroupedStyle, theme::*};
        fn theme(t: &mut Theme) { t.style.user_bubble = Some(rgb(0xd6e9e1)); }
        fn main() {
            let style=GroupedStyle::with_component_type("trial",|b| {
                b.theme=Some(Snapshot::capture(theme)?);
                Ok(())
            });
            puppyone_desktop::launch_with_regions(style,|r| r);
        }
    "#,
    )
    .unwrap();
    assert!(
        super::super::native_window(&cache, &kit, stage.path(), &cancel)
            .unwrap()
            .is_file()
    );
}

#[test]
fn response_must_be_complete_and_verified_before_publish() {
    let cache = tempfile::tempdir().unwrap();
    let dest = cache.path().join("part");
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect_policy(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for (status, bytes, ok) in [
        (302, "pass", false),
        (200, "bad", false),
        (200, "empty", false),
        (200, "fail", false),
        (200, "pass", true),
    ] {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = url::Url::parse(&format!("http://{}/sdk", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut req = [0; 2048];
            let _ = stream.read(&mut req);
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bytes}",
                bytes.len()
            );
        });
        let result = rt.block_on(fetch_part(&client, url, &dest, 4, &digest(b"pass"), |_| {}));
        worker.join().unwrap();
        assert_eq!(result.is_ok(), ok, "{result:?}");
        assert_eq!(dest.exists(), ok);
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "installs an isolated Rust toolchain for the macOS distribution smoke test"]
fn live_private_toolchain() {
    let root = PathBuf::from(std::env::var_os("PUPPYONE_SDK_SMOKE").unwrap());
    let cache = root.join("cache");
    let sdk = Sdk::read(root.join("resources"), Channel::Stable).unwrap();
    let cancel = AtomicBool::new(false);
    assert!(sdk.valid(&sdk.directory(&cache)));
    assert_eq!(
        sdk.digest,
        "331b17967ea0718db61414ded418a1062a41d857f813e7e42dc7ded0e71618df"
    );
    assert_eq!(
        std::env::var_os("RUSTUP_HOME").map(PathBuf::from),
        Some(root.join("empty-rustup"))
    );
    assert!(sdk.needs(&cache, &cancel).unwrap().rust);
    sdk.prepare(&cache, &cancel, |p| println!("{p:?}")).unwrap();
    assert!(!sdk.needs(&cache, &cancel).unwrap().missing());
    assert!(cache.join("rust/ready").is_file());
}
