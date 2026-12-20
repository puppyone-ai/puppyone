use super::*;
use crate::{Change, ComputerInfo, ComputerKind, MarkKind, file_markup};
use po_client::features::session_ports::cloud_computer::Pace;
use po_workspace::cloud::auth::account_fixture;
use std::fs;

struct Events;
impl crate::MobileEvents for Events {
    fn changed(&self, _: Change) {}
}

fn fixture() -> (tempfile::TempDir, Arc<Shared>, Arc<Workspace>) {
    let temp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(temp.path()).unwrap();
    let mut places = crate::places::State::default();
    places.computers.push(ComputerInfo {
        compute: Default::default(),
        id: "project".into(),
        name: "Test".into(),
        kind: ComputerKind::Cloud,
        shape: String::new(),
        color: String::new(),
        space_id: None,
        space_name: None,
        updated_ms: None,
        can_rename: false,
        can_delete: false,
    });
    let shared = Arc::new(Shared {
        broker: account_fixture().0,
        events: Arc::new(Events),
        places: Mutex::new(places),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    files::install_fixture(&shared, ws.clone());
    (temp, shared, ws)
}

fn begin(shared: &Arc<Shared>, path: &str) -> Result<OpenFileEdit, MobileError> {
    let (origin, ws) = cloud(shared, "project".into())?;
    open(origin, ws, path)
}

#[test]
fn registry_does_not_grant_writes_for_unknown_or_office_files() {
    for file in [
        "a.mdx", "a.docx", "a.xlsx", "a.nope", "a.html", "a.pdf", "a.png",
    ] {
        assert_eq!(editor(file), FileEditorKind::Preview, "{file}");
    }
    for (file, kind) in [
        ("a.md", FileEditorKind::Markdown),
        ("a.csv", FileEditorKind::Csv),
        ("a.tsv", FileEditorKind::Tsv),
        ("a.json", FileEditorKind::Text),
        ("a.txt", FileEditorKind::Text),
    ] {
        assert_eq!(editor(file), kind);
    }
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
fn marks_are_utf16_and_opaque_blocks_do_not_emit_nested_styles() {
    let text = "---\nkey: **locked**\n---\n# 🐕中文 **好**\n- [x] hello\n\n|a|b|\n|-|-|\n|**x**|y|\n\n$$x$$\n";
    let marks = file_markup(text.into());
    let strong: Vec<_> = marks
        .iter()
        .filter(|m| m.kind == MarkKind::Strong)
        .collect();
    assert_eq!(strong.len(), 1);
    let m = strong[0];
    let utf16: Vec<_> = text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&utf16[m.body_start as usize..m.body_end as usize]).unwrap(),
        "好"
    );
    for kind in [
        MarkKind::Heading,
        MarkKind::Task,
        MarkKind::Table,
        MarkKind::Locked,
    ] {
        assert!(marks.iter().any(|m| m.kind == kind));
    }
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
