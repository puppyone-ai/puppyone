use super::*;
use crate::Change;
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
    files::install_fixture(&shared, ws.clone());
    (temp, shared, ws)
}

fn begin(shared: &Arc<Shared>, path: &str) -> Result<OpenFileEdit, MobileError> {
    let target = shared.places().computers[0].target.clone();
    let (origin, ws) = cloud(shared, target)?;
    open(origin, ws, path)
}

#[test]
fn versioned_save_preserves_bom_and_crlf_then_conflicts_without_rebasing() {
    let (root, shared, ws) = fixture();
    let path = root.path().join("notes.md");
    fs::write(&path, "\u{feff}# notes\r\n").unwrap();
    assert!(
        preview(&ws, "notes.md", || false)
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
    let changed =
        |path: &str| WatchEvent::Changed(vec![RelativePath::new(Path::new(path)).unwrap()]);
    crate::runtime::get().block_on(async {
        let watch = mobile
            .watch_file(mobile.computers()[0].target.clone(), "docs/note.md".into())
            .await
            .unwrap();
        let next = || timeout(Duration::from_secs(1), watch.next_change(8));
        assert!(next().await.unwrap().unwrap()); // registration
        assert_eq!(provider.subscribers(), 1);
        provider.publish(changed("docs/unrelated.md"));
        assert!(
            timeout(Duration::from_millis(450), watch.next_change(8))
                .await
                .is_err()
        );
        for event in [
            changed("docs/note.md"),
            changed("docs"),
            WatchEvent::Invalidated,
        ] {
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
        assert!(
            mobile
                .watch_file(mobile.computers()[0].target.clone(), "../test.txt".into())
                .await
                .is_err()
        );
        let reader = mobile
            .watch_file(mobile.computers()[0].target.clone(), "test.txt".into())
            .await
            .unwrap();
        let waiting = reader.clone();
        let task = tokio::spawn(async move { while waiting.next_change(3).await.unwrap() {} });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!task.is_finished());
        reader.stop();
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    });
}

#[test]
fn relogin_hides_open_cloud_files_even_before_the_account_event() {
    let (root, shared, ws) = fixture();
    fs::write(root.path().join("note.txt"), "old login").unwrap();
    let edit = begin(&shared, "note.txt").unwrap();
    let target = shared.places().computers[0].target.clone();
    assert!(files::read(&shared, &target, "note.txt").is_ok());
    po_client::cloud_access::account::sign_in_again(&shared.broker, "alice");
    // The same project may already have reappeared in the new directory.
    let fresh = shared.places().admit_fixture("project");
    assert_ne!(fresh, target);
    assert!(files::read(&shared, &fresh, "note.txt").is_err());
    assert!(files::read(&shared, &target, "note.txt").is_err());
    assert!(files::list(&shared, &target, "").is_err());
    assert!(files::workspace_handle(&shared, &target).is_none());
    assert_eq!(files::state(&shared, &target), files::FilesState::Closed);
    assert!(ws.read(std::path::Path::new("note.txt")).is_err());
    assert!(begin(&shared, "note.txt").is_err());
    assert!(edit.handle.submit("old login", "changed".into()).is_err());
    assert_eq!(
        fs::read_to_string(root.path().join("note.txt")).unwrap(),
        "old login"
    );
}

#[test]
fn cloud_file_actions_keep_the_admission_from_the_original_tap() {
    let (root, shared, _) = fixture();
    let path = root.path().join("notes.md");
    fs::write(&path, "first").unwrap();
    let old = shared.places().computers[0].target.clone();
    let edit = begin(&shared, "notes.md").unwrap();
    crate::places::clear(&shared);
    let next = files::install_fixture(&shared, Workspace::open(root.path()).unwrap());
    assert_ne!(old, next);
    assert!(files::list(&shared, &old, "").is_err());
    assert!(files::read(&shared, &old, "notes.md").is_err());
    assert!(cloud(&shared, old.clone()).is_err());
    assert!(edit.handle.submit("first", "stale".into()).is_err());
    let mobile = Mobile {
        shared: shared.clone(),
    };
    crate::runtime::get().block_on(async {
        assert!(mobile.watch_file(old, "notes.md".into()).await.is_err());
        assert!(mobile.read_file(next, "notes.md".into()).await.is_ok());
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "first");
}

#[test]
fn preview_open_and_save_use_one_provider_limited_utf8_budget() {
    use po_client::application::workspace::testing::Memory;
    let (_root, shared, _) = fixture();
    let mut memory = Memory::new("memory://editor-limits/test/");
    memory.descriptor.limits.text_bytes = 8;
    let ws = Workspace::from_provider(Arc::new(memory)).unwrap();
    files::install_fixture(&shared, ws.clone());
    let info = preview(&ws, "note.md", || true).unwrap();
    assert_eq!(info.editor, FileEditorKind::Markdown);
    assert_eq!(info.max_bytes, 8);
    assert!(info.read_only_reason.is_none());
    let edit = begin(&shared, "note.md").unwrap();
    assert_eq!(edit.max_bytes, info.max_bytes);
    for invalid in ["🐕🐕!", "bad\0", "bad\r"] {
        assert!(edit.handle.submit(&edit.text, invalid.into()).is_err());
    }
    assert!(edit.handle.submit(&edit.text, "🐕🐕".into()).is_ok());
    assert_eq!(ws.read(Path::new("note.md")).unwrap().text, "🐕🐕");
}

#[test]
fn editor_formats_and_host_dialect_limit_writes_even_on_writable_workspaces() {
    use po_client::application::workspace::testing::Memory;
    use po_contracts::formats::markdown::MarkdownDialect;
    let (_root, shared, ws) = fixture();
    for (path, expected, bytes) in [
        ("a.md", FileEditorKind::Markdown, 128 * 1024),
        ("a.txt", FileEditorKind::Text, 1024 * 1024),
        ("a.csv", FileEditorKind::Csv, 512 * 1024),
        ("a.tsv", FileEditorKind::Tsv, 512 * 1024),
        ("a.png", FileEditorKind::Preview, 0),
    ] {
        let policy = ws.mobile_editor(path);
        assert_eq!(policy.kind(), expected, "{path}");
        assert_eq!(policy.max_bytes(), bytes.min(ws.text_limit()));
        assert!(!policy.accepts(&"x".repeat(policy.max_bytes() + 1)));
        assert_eq!(policy.accepts(&"x".repeat(policy.max_bytes())), bytes > 0);
    }
    let mut host = Memory::new("memory://editor-mdx/test/");
    host.markdown_dialect = Some(MarkdownDialect::OpenKnowledgeMdx);
    let mdx = Workspace::from_provider(Arc::new(host)).unwrap();
    files::install_fixture(&shared, mdx.clone());
    assert_eq!(mdx.mobile_editor("note.md").kind(), FileEditorKind::Preview);
    assert!(begin(&shared, "note.md").is_err());
}
