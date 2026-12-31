use super::*;
use crate::Change;
use po_client::application::computers::cloud::Pace;
use po_client::application::workspace::contracts::{
    Capabilities, Descriptor, Entry, EntryStat, Error as WsError, ErrorKind, Limits, PreviewData,
    RelativePath, Result as WsResult, Revision, StorageId, TextSnapshot, WriteResult,
};
use po_client::application::workspace::ports::{
    DataPort, DocumentStoragePort, Notify, ResourcePort, ResourceWatchPort, WatchSubscription,
};
use po_client::cloud_access::account::{
    account_fixture, responding_account_fixture, sign_in_fixture,
};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;

struct RecordingEvents(Mutex<Vec<Change>>);
impl crate::MobileEvents for RecordingEvents {
    fn changed(&self, change: Change) {
        self.0.lock().unwrap().push(change);
    }
}

struct InMemoryFilesProvider {
    descriptor: Descriptor,
    oversize_image: bool,
    authority_lost: Arc<std::sync::atomic::AtomicBool>,
}

impl InMemoryFilesProvider {
    fn new(oversize_image: bool) -> (Self, Arc<std::sync::atomic::AtomicBool>) {
        let authority_lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        (
            Self {
                descriptor: Descriptor {
                    limits: Limits::LOCAL,
                    storage: StorageId::new("memory://mobile-files-test/").unwrap(),
                    name: "MobileTest".into(),
                    local_root: None,
                    capabilities: Capabilities {
                        read: true,
                        write: false,
                        preview: true,
                        ..Default::default()
                    },
                },
                oversize_image,
                authority_lost: authority_lost.clone(),
            },
            authority_lost,
        )
    }
}

impl DataPort for InMemoryFilesProvider {
    fn descriptor(&self) -> Descriptor {
        self.descriptor.clone()
    }
    fn check_authority(&self) -> WsResult<()> {
        if self
            .authority_lost
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(WsError::new(
                ErrorKind::PermissionDenied,
                "workspace replaced",
            ));
        }
        Ok(())
    }
    fn list(&self, _: &RelativePath) -> WsResult<Vec<Entry>> {
        Ok(vec![
            Entry {
                path: RelativePath::new(Path::new(".git")).unwrap(),
                name: ".git".into(),
                folder: true,
                size: None,
                modified_ms: None,
                empty: Some(false),
            },
            Entry {
                path: RelativePath::new(Path::new("zeta.rs")).unwrap(),
                name: "zeta.rs".into(),
                folder: false,
                size: Some(256),
                modified_ms: Some(1_755_594_000_000),
                empty: None,
            },
            Entry {
                path: RelativePath::new(Path::new("Alpha.md")).unwrap(),
                name: "Alpha.md".into(),
                folder: false,
                size: Some(1024),
                modified_ms: Some(1_755_594_000_000),
                empty: None,
            },
            Entry {
                path: RelativePath::new(Path::new("src")).unwrap(),
                name: "src".into(),
                folder: true,
                size: None,
                modified_ms: None,
                empty: Some(false),
            },
            Entry {
                path: RelativePath::new(Path::new("docs")).unwrap(),
                name: "docs".into(),
                folder: true,
                size: None,
                modified_ms: None,
                empty: Some(true),
            },
        ])
    }
}

impl DocumentStoragePort for InMemoryFilesProvider {
    fn read(&self, path: &RelativePath) -> WsResult<TextSnapshot> {
        let text = match path.as_path().to_str() {
            Some("zeta.rs") => "fn main() {}\n",
            Some("Alpha.md") => "# Alpha\n",
            _ => return Err(WsError::new(ErrorKind::NotFound, "not found")),
        };
        Ok(TextSnapshot {
            encoding: Default::default(),
            line_ending: Default::default(),
            revision: Revision("rev-1".into()),
            text: text.into(),
        })
    }
    fn write(&self, _: &RelativePath, _: &Revision, _: &str) -> WsResult<WriteResult> {
        Err(WsError::unsupported())
    }
}

impl ResourcePort for InMemoryFilesProvider {
    fn preview(&self, path: &RelativePath) -> WsResult<PreviewData> {
        if path.as_path() == Path::new("photo.png") {
            let bytes = if self.oversize_image {
                vec![0u8; (MAX_PREVIEW_BYTES as usize) + 1]
            } else {
                vec![0x89, b'P', b'N', b'G']
            };
            return Ok(PreviewData::Bytes {
                mime: "image/png".into(),
                bytes: Arc::from(bytes),
            });
        }
        Err(WsError::new(ErrorKind::NotFound, "not found"))
    }
    fn stat_entry(&self, _: &RelativePath) -> WsResult<EntryStat> {
        Ok(EntryStat {
            size: 4,
            is_file: true,
            readonly: true,
        })
    }
    fn read_head(&self, _: &RelativePath, _: usize) -> WsResult<Vec<u8>> {
        Ok(vec![0x89, b'P', b'N', b'G'])
    }
}

impl ResourceWatchPort for InMemoryFilesProvider {
    fn watch(&self, _: &RelativePath, _: &Revision, _: Notify) -> WsResult<WatchSubscription> {
        Err(WsError::unsupported())
    }
}

fn make_shared(
    broker: Arc<po_client::cloud_access::account::Broker>,
) -> (Arc<Shared>, Arc<RecordingEvents>) {
    let events = Arc::new(RecordingEvents(Mutex::new(Vec::new())));
    let shared = Arc::new(Shared {
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: events.clone(),
        places: Mutex::new(crate::places::State::default()),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    (shared, events)
}

#[test]
fn entry_formatting_uses_core_files_browser_formatters() {
    let file = entry_from_node(
        po_contracts::model::Node {
            name: "report.md".into(),
            folder: false,
            path: PathBuf::from("docs\\report.md"),
            size: Some(43_008),
            modified_ms: Some(1_755_594_000_000), // 2025-08-19
            ..Default::default()
        },
        "Today",
        "Yesterday",
    );
    assert_eq!(file.path, "docs/report.md");
    assert_eq!(file.kind, "markdown");
    assert_eq!(file.kind, file_display_kind("docs/Report.Final.MD"));
    for name in ["Makefile", "file.tar.gz", ".env", "data.json", "archive/notes.py", "未知"] {
        assert_eq!(file_display_kind(name), formats::of(name).semantic_kind());
    }
    assert_eq!(file.size_text, "42 KB");
    assert!(file.modified_text.starts_with("2025-08-1"));

    let folder = entry_from_node(
        po_contracts::model::Node {
            name: "empty".into(),
            folder: true,
            path: PathBuf::from("empty"),
            size: Some(4096),
            modified_ms: Some(1_755_594_000_000),
            empty: Some(true),
            ..Default::default()
        },
        "Today",
        "Yesterday",
    );
    assert_eq!(folder.size_text, "");
    assert_eq!(folder.modified_text, "");
    assert_eq!(folder.empty, Some(true));
}

#[test]
fn list_read_clear_and_lost_workspace_recovery_work_in_memory() {
    let (broker, _browser) = account_fixture();
    let (shared, events) = make_shared(broker);
    let target = shared.places().admit_fixture("proj-1");
    let big = shared.places().admit_fixture("proj-big");

    assert_eq!(state(&shared, &target), FilesState::Closed);
    assert!(list(&shared, &target, "").is_err());
    assert!(read(&shared, &target, "zeta.rs").is_err());

    // Wake policy None does not wake a closed computer.
    open(&shared, target.clone(), None, false);
    assert_eq!(state(&shared, &target), FilesState::Closed);

    let (provider, authority_lost) = InMemoryFilesProvider::new(false);
    let ws = Workspace::from_provider(Arc::new(provider)).unwrap();
    sessions(&shared).slots.insert(
        target.clone(),
        Slot {
            state: FilesState::Ready,
            workspace: Some(ws.clone()),
            ..Default::default()
        },
    );
    assert_eq!(state(&shared, &target), FilesState::Ready);

    // Hidden entries (.git) excluded; folders sorted first, then files case-insensitively.
    let rows = list(&shared, &target, "").unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["docs", "src", "Alpha.md", "zeta.rs"]);
    assert!(rows[0].folder && rows[0].kind == "folder");
    assert!(!rows[3].folder && rows[3].kind == "code");

    // read() returns Text for code, Bytes for image, NoPreview for archive.
    match read(&shared, &target, "zeta.rs").unwrap() {
        FileContent::Text {
            text,
            kind,
            language,
        } => {
            assert_eq!(text, "fn main() {}\n");
            assert_eq!(kind, "code");
            assert_eq!(language.as_deref(), Some("rust"));
        }
        other => panic!("expected Text, got {other:?}"),
    }
    match read(&shared, &target, "photo.png").unwrap() {
        FileContent::Bytes { bytes, mime, kind } => {
            assert_eq!(bytes, vec![0x89, b'P', b'N', b'G']);
            assert_eq!(mime, formats::preferred_mime("photo.png").unwrap());
            assert_eq!(kind, "image");
        }
        other => panic!("expected Bytes, got {other:?}"),
    }
    match read(&shared, &target, "bundle.zip").unwrap() {
        FileContent::NoPreview { kind } => assert_eq!(kind, "archive"),
        other => panic!("expected NoPreview, got {other:?}"),
    }

    // Losing provider authority makes the next read close the slot and notify Change::Files.
    authority_lost.store(true, std::sync::atomic::Ordering::Release);
    assert!(ws.lost());
    assert!(list(&shared, &target, "").is_err());
    assert_eq!(state(&shared, &target), FilesState::Closed);
    assert!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Change::Files { computer_id } if computer_id == "proj-1"))
    );

    // Oversize image preview fails gracefully.
    let (big_provider, _) = InMemoryFilesProvider::new(true);
    let big_ws = Workspace::from_provider(Arc::new(big_provider)).unwrap();
    sessions(&shared).slots.insert(
        big.clone(),
        Slot {
            state: FilesState::Ready,
            workspace: Some(big_ws),
            ..Default::default()
        },
    );
    let err = read(&shared, &big, "photo.png").unwrap_err();
    assert!(err.to_string().contains("Too big"));

    // A sign-out event revokes and removes all slots.
    shared.broker.sign_out();
    account_changed(&shared);
    assert_eq!(state(&shared, &big), FilesState::Closed);
}

#[test]
fn versions_and_version_paginate_merge_and_decode_changes() {
    let (signed_out, _b, _c) = sign_in_fixture();
    let (out_shared, _) = make_shared(signed_out);
    let expired = MachineTarget::cloud("proj-1".into(), "expired");
    assert_eq!(
        versions(&out_shared, &expired, false)
            .unwrap_err()
            .to_string(),
        "Signed out."
    );
    assert_eq!(
        version(&out_shared, &expired, "abc")
            .unwrap_err()
            .to_string(),
        "Signed out."
    );

    let snap = "a".repeat(64);
    let c1 = "1".repeat(40);
    let c2 = "2".repeat(40);
    let snap_for_resp = snap.clone();
    let c1_for_resp = c1.clone();
    let c2_for_resp = c2.clone();
    let (broker, _browser) = responding_account_fixture(Arc::new(move |req| {
        if req.path == "/content/proj-1/commits" {
            let has_cursor = req.query.iter().any(|(k, _)| k == "cursor");
            if !has_cursor {
                return Ok(json!({
                    "data": {
                        "project_id": "proj-1",
                        "snapshot_id": snap_for_resp,
                        "head_commit_id": c1_for_resp,
                        "refs_included": true,
                        "refs": [{
                            "ref_name": "refs/heads/main",
                            "ref_type": "branch",
                            "commit_id": c1_for_resp
                        }],
                        "has_more": true,
                        "next_cursor": "cursor-2",
                        "total": 2,
                        "graph_health": "complete",
                        "unreadable_commit_ids": [],
                        "commits": [{
                            "commit_id": c1_for_resp,
                            "parent_ids": [c2_for_resp],
                            "who": "Alice",
                            "message": "First line\n\nBody details",
                            "changes": [],
                            "changes_loaded": false,
                            "created_at": "2026-12-11T02:00:00Z"
                        }]
                    }
                }));
            }
            return Ok(json!({
                "data": {
                    "project_id": "proj-1",
                    "snapshot_id": snap_for_resp,
                    "head_commit_id": c1_for_resp,
                    "refs_included": false,
                    "refs": [],
                    "has_more": false,
                    "next_cursor": null,
                    "total": 2,
                    "graph_health": "complete",
                    "unreadable_commit_ids": [],
                    "commits": [{
                        "commit_id": c2_for_resp,
                        "parent_ids": [],
                        "who": "Bob",
                        "message": "Initial commit",
                        "changes": [],
                        "changes_loaded": false,
                        "created_at": "2026-12-10T01:00:00Z"
                    }]
                }
            }));
        }
        if req.path == "/content/proj-1/commit-detail" {
            return Ok(json!({
                "data": {
                    "commit_id": c1_for_resp,
                    "parent_ids": [c2_for_resp],
                    "who": "Alice",
                    "message": "First line\n\nBody details",
                    "changes_loaded": true,
                    "created_at": "2026-12-11T02:00:00Z",
                    "changes": [
                        { "path": "a.txt", "action": "add" },
                        { "path": "b.txt", "action": "modify" },
                        { "path": "c.txt", "action": "delete" }
                    ]
                }
            }));
        }
        Err(po_client::cloud_access::account::Error::Http(404))
    }));

    let (shared, _) = make_shared(broker);
    let target = shared.places().admit_fixture("proj-1");
    let invalid = MachineTarget::cloud("../escape".into(), "invalid");
    assert!(versions(&shared, &invalid, false).is_err());

    let page1 = versions(&shared, &target, false).unwrap();
    assert_eq!(page1.total, 2);
    assert!(page1.has_more);
    assert_eq!(page1.versions.len(), 1);
    assert_eq!(page1.versions[0].id, c1);
    assert_eq!(page1.versions[0].message, "First line");
    assert_eq!(page1.versions[0].labels, vec!["main"]);
    assert!(page1.versions[0].current);
    assert!(!page1.versions[0].changes_loaded);

    let page2 = versions(&shared, &target, true).unwrap();
    assert!(!page2.has_more);
    assert_eq!(page2.versions.len(), 2);
    assert_eq!(page2.versions[1].id, c2);

    let detail = version(&shared, &target, &c1).unwrap();
    assert!(detail.changes_loaded);
    assert_eq!(detail.changes.len(), 3);
    assert_eq!(detail.changes[0].kind, ChangeKind::Added);
    assert_eq!(detail.changes[1].kind, ChangeKind::Modified);
    assert_eq!(detail.changes[2].kind, ChangeKind::Deleted);
    assert_eq!(detail.labels, vec!["main"]);
    assert!(detail.current);
}

#[test]
fn in_flight_reads_and_opening_updates_are_scoped_to_the_login() {
    let (broker, _browser) = account_fixture();
    let (shared, _) = make_shared(broker);
    let first = shared.broker.signed_in_binding().unwrap();
    let ws = Workspace::from_provider(Arc::new(InMemoryFilesProvider::new(false).0)).unwrap();
    let target = install_fixture(&shared, ws.clone());
    let next = Workspace::from_provider(Arc::new(InMemoryFilesProvider::new(false).0)).unwrap();
    let result = with_workspace(&shared, &target, |_| {
        po_client::cloud_access::account::sign_in_again(&shared.broker, "alice");
        install_fixture(&shared, next.clone());
        Ok("previous account")
    });
    assert!(result.is_err());
    assert!(ws.list(std::path::Path::new("")).is_err());
    // Even an identical local run number cannot reuse an older login.
    let current = shared.places().computers[0].target.clone();
    assert!(!set(&shared, &first, &target, 0, FilesState::Closed));
    account_changed(&shared);
    assert_eq!(state(&shared, &current), FilesState::Ready);
    assert!(Arc::ptr_eq(
        &workspace_handle(&shared, &current).unwrap(),
        &next
    ));
    assert!(next.list(std::path::Path::new("")).is_ok());
}

#[test]
fn removing_and_relisting_project_before_worker_start_invalidates_both_history_requests() {
    let (broker, _) =
        responding_account_fixture(Arc::new(|_| panic!("withdrawn read reached the network")));
    let (shared, _) = make_shared(broker);
    let target = shared.places().admit_fixture("proj-1");
    let first = history_project(&shared, &target).unwrap();
    let detail = history_project(&shared, &target).unwrap();
    crate::places::clear(&shared);
    let next = shared.places().admit_fixture("proj-1");
    assert!(history_project(&shared, &target).is_err());
    let fresh = history_project(&shared, &next).unwrap();
    assert!(fresh.current());
    assert!(!first.current() && !detail.current());
    assert!(versions_for(&shared, &target, false, first).is_err());
    assert!(version_for(&shared, &target, &"a".repeat(64), detail).is_err());
    assert!(sessions(&shared).slots.is_empty());
}
