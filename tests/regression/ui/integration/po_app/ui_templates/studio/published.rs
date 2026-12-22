use super::*;

fn fixture(root: &Path) -> (Release, Program) {
    let mut release = Release::new("creative-example", "save-one").unwrap();
    release.folder.config = root.join("user");
    release.folder.cache = root.join("cache");
    release.approvals = root.join("profile");
    fs::create_dir_all(&release.folder.cache).unwrap();
    let exe = executable(root);
    fs::write(&exe, b"example executable").unwrap();
    let kit = root.join("native-1");
    fs::create_dir(&kit).unwrap();
    fs::write(kit.join("externs.txt"), "puppyone_desktop=runtime").unwrap();
    fs::write(kit.join("runtime"), "lib").unwrap();
    let program = Program::read(&exe, &kit, blake3::hash(b"one")).unwrap();
    (release, program)
}

#[test]
fn only_an_approved_generation_with_matching_inputs_kit_and_bytes_can_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let (release, p) = fixture(temp.path());
    let load = |release: &Release, kit: &Path, hash| {
        let stage = tempfile::tempdir().unwrap();
        let restored = release.cached_program(stage.path(), kit, hash);
        if let Some(r) = &restored {
            assert_eq!(r.exe, executable(stage.path()));
            assert_eq!(r.digest, p.digest);
        }
        restored.is_some()
    };
    assert!(!load(&release, &p.kit, p.inputs));
    assert!(release.store(&p, blake3::hash(b"other")).is_err());
    release.store(&p, p.inputs).unwrap();
    assert!(load(&release, &p.kit, p.inputs));
    assert!(!load(&release, &p.kit, blake3::hash(b"updated")));
    assert!(!load(&release, &temp.path().join("native-2"), p.inputs));
    fs::write(p.kit.join("runtime"), "changed runtime").unwrap();
    assert!(!load(&release, &p.kit, p.inputs));
    fs::write(p.kit.join("runtime"), "lib").unwrap();
    let mut copy = release.clone();
    copy.folder.id = "creative-copy".into();
    assert!(!load(&copy, &p.kit, p.inputs));
    copy = release.clone();
    copy.generation = "save-two".into();
    assert!(!load(&copy, &p.kit, p.inputs));
    fs::write(executable(&release.cached(&p.digest)), b"changed cache").unwrap();
    assert!(!load(&release, &p.kit, p.inputs));
    release.store(&p, p.inputs).unwrap();
    assert!(load(&release, &p.kit, p.inputs));
    fs::write(&p.exe, b"changed after first frame").unwrap();
    assert!(release.store(&p, p.inputs).is_err());
    fs::remove_file(release.approvals.join(release.key())).unwrap();
    assert!(!load(&release, &p.kit, p.inputs));
}

#[test]
fn invalid_generation_and_changed_sources_cannot_authorize_a_build() {
    assert!(Release::new("official", "save-a").is_err());
    assert!(Release::new("creative-a", "save-../escape").is_err());
    let tmp = tempfile::tempdir().unwrap();
    let (release, p) = fixture(tmp.path());
    fs::create_dir_all(release.source()).unwrap();
    fs::write(release.source().join("native.rs"), "changed").unwrap();
    assert!(
        matches!(release.launch(Some(p.inputs),&AtomicBool::new(false)),Err(message) if message.contains("changed"))
    );
}
