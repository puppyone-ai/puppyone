use super::*;
use core::prelude::v1::test;

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A repository and a linked worktree of it: their common Git directory.
struct Linked {
    _root: tempfile::TempDir,
    _linked: tempfile::TempDir,
    common: PathBuf,
    linked_common: PathBuf,
}
fn linked() -> Linked {
    let root = tempfile::tempdir().unwrap();
    let linked = tempfile::tempdir().unwrap();
    let worktree = linked.path().join("linked");
    git(root.path(), &["init", "-q"]);
    std::fs::write(root.path().join("README.md"), "lease\n").unwrap();
    git(root.path(), &["add", "README.md"]);
    git(
        root.path(),
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "commit",
            "-qm",
            "initial",
        ],
    );
    git(
        root.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "lease-linked",
            worktree.to_str().unwrap(),
        ],
    );
    let common = |cwd: &Path| {
        cwd.join(git(cwd, &["rev-parse", "--git-common-dir"]))
            .canonicalize()
            .unwrap()
    };
    Linked {
        common: common(root.path()),
        linked_common: common(&worktree),
        _root: root,
        _linked: linked,
    }
}
fn dead_lease(common: &Path) -> PathBuf {
    let directory = common.join("puppyone");
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join(FILENAME);
    let now = SystemTime::now();
    let lease = json!({
        "version": 1, "owner_token": "dead-owner", "pid": 999_999,
        "heartbeat_at": iso(now), "expires_at": iso(now + Duration::from_secs(60)),
    });
    assert!(create(&path, &lease).unwrap());
    path
}
fn owner_of(path: &Path) -> Value {
    read(path).unwrap().unwrap()
}

/// `serializes linked worktrees through the shared Git commonDir`.
#[test]
fn linked_worktrees_contend_on_the_common_directory() {
    let fixture = linked();
    assert_eq!(fixture.common, fixture.linked_common);
    let options = Options::default();
    let held = acquire(&fixture.common, &options).unwrap();
    let refused = acquire(&fixture.linked_common, &options).err().unwrap();
    assert_eq!(
        (refused.code, refused.retryable),
        (Code::JournalIoFailed, true)
    );
    let path = fixture.common.join("puppyone").join(FILENAME);
    assert_eq!(owner_of(&path)["pid"], std::process::id());
    drop(held);
    assert!(!path.exists(), "released");
    drop(acquire(&fixture.linked_common, &options).unwrap());
}

/// `never steals an expired lease while its owner PID is alive`.
#[test]
fn a_live_owner_keeps_its_lease_past_its_expiry() {
    let fixture = linked();
    let clock = Arc::new(Mutex::new(SystemTime::now()));
    let now = clock.clone();
    let options = Options {
        now: Arc::new(move || *now.lock().unwrap()),
        alive: Arc::new(|_| true),
        observed: None,
    };
    let held = acquire(&fixture.common, &options).unwrap();
    *clock.lock().unwrap() += Duration::from_secs(24 * 60 * 60);
    let refused = acquire(&fixture.linked_common, &options).err().unwrap();
    assert_eq!(refused.code, Code::JournalIoFailed);
    drop(held);
}

/// `reclaims a lease owned by a dead PID even before its timestamp
/// expires`.
#[test]
fn a_dead_owners_lease_is_reclaimed_before_its_expiry() {
    let fixture = linked();
    let path = dead_lease(&fixture.common);
    let options = Options {
        alive: Arc::new(|_| false),
        ..Options::default()
    };
    let held = acquire(&fixture.linked_common, &options).unwrap();
    let owner = owner_of(&path);
    assert_eq!(owner["pid"], std::process::id());
    assert_eq!(owner["owner_token"], held.token());
}

/// `serializes two contenders that both observed the same dead lease`:
/// both read the dead owner's lease before either reclaims it; one
/// takes it over, the other is refused.
#[test]
fn two_contenders_for_one_dead_lease_are_serialized() {
    let fixture = linked();
    let path = dead_lease(&fixture.common);
    let both = Arc::new(std::sync::Barrier::new(2));
    let options = Options {
        alive: Arc::new(|pid| pid == std::process::id()),
        observed: Some(Arc::new(move |lease| {
            if lease["owner_token"] == "dead-owner" {
                both.wait();
            }
        })),
        ..Options::default()
    };
    let contenders = [fixture.common.clone(), fixture.linked_common.clone()].map(|common| {
        let options = options.clone();
        std::thread::spawn(move || acquire(&common, &options))
    });
    let results: Vec<_> = contenders.into_iter().map(|c| c.join().unwrap()).collect();
    let (held, refused): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!((held.len(), refused.len()), (1, 1));
    let refused = refused.into_iter().next().unwrap().err().unwrap();
    assert_eq!(refused.code, Code::JournalIoFailed);
    let held = held.into_iter().next().unwrap().unwrap();
    assert_eq!(owner_of(&path)["owner_token"], held.token());
}
