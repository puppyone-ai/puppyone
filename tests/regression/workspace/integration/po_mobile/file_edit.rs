use super::*;
use crate::{Change, ComputerInfo, MachineTarget};
use po_client::application::computers::cloud::Pace;
use po_client::cloud_access::account::account_fixture;
use std::fs;

struct Events;
impl crate::MobileEvents for Events {
    fn changed(&self, _: Change) {}
}

fn fixture() -> (tempfile::TempDir, Arc<Shared>, Arc<Workspace>) {
    let temp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(temp.path()).unwrap();
    let shared = Arc::new(Shared {
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker: account_fixture().0,
        events: Arc::new(Events),
        places: Mutex::default(),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    shared.places().computers.push(ComputerInfo {
        compute: Default::default(),
        compute_issue: None,
        target: MachineTarget::cloud("project".into(), "test"),
        name: "Test".into(),
        shape: String::new(),
        color: String::new(),
        space_id: None,
        space_name: None,
        updated_ms: None,
        can_rename: false,
        can_delete: false,
    });
    files::install_fixture(&shared, ws.clone());
    (temp, shared, ws)
}

fn begin(shared: &Arc<Shared>, path: &str) -> Result<OpenFileEdit, MobileError> {
    let (origin, ws) = cloud(shared, "project".into())?;
    open(origin, ws, path)
}

#[test]
fn versioned_save_preserves_bom_and_crlf_then_conflicts_without_rebasing() {
    let (root, shared, ws) = fixture();
    let path = root.path().join("notes.md");
    fs::write(&path, "\u{feff}# notes\r\n").unwrap();
    assert!(
        preview(&ws, "notes.md", false)
            .unwrap()
            .read_only_reason
            .is_some()
    );
    let a = begin(&shared, "notes.md").unwrap();
    let b = begin(&shared, "notes.md").unwrap();
    assert_eq!(a.text, "# notes\n");
    let new = "# 中文 🐕\n";
    assert!(matches!(
        a.handle.submit(&a.text, new.into()),
        Ok(FileSaveResult::Saved { .. })
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}# 中文 🐕\r\n");
    assert!(
        matches!(b.handle.submit(&b.text,"overwrite".into()), Ok(FileSaveResult::Conflict{current}) if current == new)
    );
    assert!(b.handle.submit(new, "overwrite".into()).is_err());
    assert!(a.handle.submit(&a.text, "obsolete".into()).is_err());
    assert!(a.handle.submit(new, "next".into()).is_ok());
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}next");
}

#[test]
fn nonuniform_text_stale_binding_deleted_file_and_replaced_lease_fail_closed() {
    let (root, shared, ws) = fixture();
    let file = root.path().join("test.txt");
    fs::write(&file, "a\nb\r\n").unwrap();
    assert!(begin(&shared, "test.txt").is_err());
    fs::write(&file, "abc").unwrap();
    let a = begin(&shared, "test.txt").unwrap();
    fs::remove_file(&file).unwrap();
    assert!(a.handle.submit("abc", "new".into()).is_err());
    assert!(!file.exists());
    fs::write(&file, "abc").unwrap();
    let b = begin(&shared, "test.txt").unwrap();
    files::install_fixture(&shared, Workspace::open(root.path()).unwrap());
    assert!(b.handle.submit("abc", "new".into()).is_err());
    ws.revoke();
    let c = begin(&shared, "test.txt").unwrap();
    shared.broker.sign_out();
    assert!(c.handle.submit("abc", "new".into()).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "abc");
}

#[test]
fn file_watch_filters_named_changes_but_honors_rescans() {
    use po_client::application::workspace::{
        contracts::RelativePath, ports::WatchEvent, testing::Resources,
    };
    use std::{path::Path, time::Duration};
    use tokio::time::timeout;

    let (_root, shared, _ws) = fixture();
    let provider = Arc::new(Resources::default());
    files::install_fixture(&shared, Workspace::from_provider(provider.clone()).unwrap());
    let mobile = Mobile { shared };
    let changed = |path: &str| {
        WatchEvent::Changed(vec![RelativePath::new(Path::new(path)).unwrap()])
    };
    crate::runtime::get().block_on(async {
        let watch = mobile.watch_file("project".into(), "docs/note.md".into()).await.unwrap();
        let next = || timeout(Duration::from_secs(1), watch.next_change(8));
        assert!(next().await.unwrap().unwrap()); // registration
        assert_eq!(provider.subscribers(), 1);
        provider.publish(changed("docs/unrelated.md"));
        assert!(timeout(Duration::from_millis(450), watch.next_change(8)).await.is_err());
        for event in [changed("docs/note.md"), changed("docs"), WatchEvent::Invalidated] {
            provider.publish(event);
            assert!(next().await.unwrap().unwrap());
        }
        watch.stop();
        assert!(!next().await.unwrap().unwrap());
    });
}

#[test]
fn file_watch_rejects_escape_and_wakes_an_idle_consumer_on_stop() {
    use std::time::Duration;

    let (root, shared, _ws) = fixture();
    fs::write(root.path().join("test.txt"), "abc").unwrap();
    let mobile = Mobile { shared };
    crate::runtime::get().block_on(async {
        assert!(mobile.watch_file("project".into(), "../test.txt".into()).await.is_err());
        let reader = mobile.watch_file("project".into(), "test.txt".into()).await.unwrap();
        let waiting = reader.clone();
        let task = tokio::spawn(async move {
            while waiting.next_change(3).await.unwrap() {}
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!task.is_finished());
        reader.stop();
        tokio::time::timeout(Duration::from_secs(1), task).await.unwrap().unwrap();
    });
}

#[test]
fn relogin_hides_open_cloud_files_even_before_the_account_event() {
    let (root, shared, ws) = fixture();
    fs::write(root.path().join("note.txt"), "old login").unwrap();
    let edit = begin(&shared, "note.txt").unwrap();
    let project = shared.places().computers[0].clone();
    assert!(files::read(&shared, "project", "note.txt").is_ok());
    po_client::cloud_access::account::sign_in_again(&shared.broker, "alice");
    // The same project may already have reappeared in the new directory.
    shared.places().computers.push(project);
    assert!(files::read(&shared, "project", "note.txt").is_err());
    assert!(files::list(&shared, "project", "").is_err());
    assert!(files::workspace_handle(&shared, "project").is_none());
    assert_eq!(files::state(&shared, "project"), files::FilesState::Closed);
    assert!(ws.read(std::path::Path::new("note.txt")).is_err());
    assert!(begin(&shared, "note.txt").is_err());
    assert!(edit.handle.submit("old login", "changed".into()).is_err());
    assert_eq!(
        fs::read_to_string(root.path().join("note.txt")).unwrap(),
        "old login"
    );
}
