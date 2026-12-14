#![allow(dead_code, unused_imports)]
//! `tests/integration/agent/history/electron.agent-conversation-catalog.test.mjs`,
//! `electron.agent-history-catalog-concurrency.test.mjs` and
//! `tests/unit/agent/sessions/electron.agent-session-repository.test.mjs`.
use crate::agent::storage::agent_conversation_catalog::{
    AgentConversationCatalog, CatalogFileSystem, CatalogOptions, ReconcileScope,
};
use crate::agent::storage::agent_session_repository::AgentSessionRepository;
use crate::agent::storage::ephemeral_agent_session_cache::EphemeralAgentSessionCache;
use crate::agent::application::tests_support::run_local;
use crate::agent::contract::js;
use core::prelude::v1::test;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct Fixture {
    _directory: tempfile::TempDir,
    file_path: PathBuf,
    catalog: AgentConversationCatalog,
}

fn fixture_with(max_records: Option<i64>) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let file_path = directory.path().join("catalog.json");
    let catalog = AgentConversationCatalog::new(CatalogOptions {
        file_path: file_path.clone(),
        max_records,
        ..Default::default()
    })
    .unwrap();
    Fixture {
        _directory: directory,
        file_path,
        catalog,
    }
}

fn fixture() -> Fixture {
    fixture_with(None)
}

fn open(file_path: &Path) -> AgentConversationCatalog {
    AgentConversationCatalog::new(CatalogOptions {
        file_path: file_path.to_path_buf(),
        ..Default::default()
    })
    .unwrap()
}

fn record(provider_session_id: &str) -> Value {
    json!({
        "workspaceRoot": "/workspace",
        "runtimeId": "codex",
        "providerSessionId": provider_session_id,
        "title": "Conversation",
        "createdAt": "2026-09-01T00:00:00.000Z",
        "updatedAt": "2026-09-01T00:00:00.000Z",
    })
}

fn scope(workspace_root: &str, runtime_id: &str, ids: &[&str]) -> ReconcileScope {
    ReconcileScope {
        workspace_root: Some(workspace_root.into()),
        runtime_id: Some(runtime_id.into()),
        provider_session_ids: ids.iter().map(|id| id.to_string()).collect(),
        ..Default::default()
    }
}

fn ids(records: &[Value], key: &str) -> Vec<String> {
    records
        .iter()
        .map(|entry| entry[key].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn migrates_the_former_workbuddy_runtime_id_at_the_durable_catalog_boundary() {
    crate::install();
    run_local(async {
        let Fixture {
            _directory,
            file_path,
            ..
        } = fixture();
        let homedir = crate::platform::paths::home_dir();
        let source_scope_id =
            crate::agent::runtimes::workbuddy::workbuddy_history_source::work_buddy_history_source(
                &crate::agent::runtimes::workbuddy::workbuddy_channels::WORKBUDDY_CHINA_CHANNEL,
                &|key| std::env::var(key).ok(),
                &homedir,
            );
        std::fs::write(
            &file_path,
            json!({
                "version": 2,
                "truncated": false,
                "records": [{
                    "sessionId": "legacy-workbuddy-session",
                    "workspaceRoot": "/workspace",
                    "runtimeId": "workbuddy",
                    "runtime": { "id": "workbuddy", "displayName": "WorkBuddy", "kind": "native-cli" },
                    "providerSessionId": "native-workbuddy-thread",
                    "sourceScopeId": source_scope_id,
                    "title": "Legacy WorkBuddy session",
                    "createdAt": "2026-01-01T00:00:00.000Z",
                    "updatedAt": "2026-01-01T00:00:01.000Z",
                    "availability": "available",
                }],
            })
            .to_string(),
        )
        .unwrap();
        let catalog = open(&file_path);
        let china = catalog
            .list(
                Some("/workspace"),
                &json!({ "runtimeId": "workbuddy-china" }),
            )
            .await
            .unwrap();
        assert_eq!(china.len(), 1);
        assert_eq!(china[0]["sessionId"], "legacy-workbuddy-session");
        assert_eq!(china[0]["runtimeId"], "workbuddy-china");
        assert_eq!(china[0]["runtime"]["id"], "workbuddy-china");
        assert_eq!(china[0]["runtime"]["displayName"], "WorkBuddy (China)");
        assert!(
            catalog
                .list(
                    Some("/workspace"),
                    &json!({ "runtimeId": "workbuddy-international" })
                )
                .await
                .unwrap()
                .is_empty()
        );
    });
}

// ---------------------------------------------------------------------------
// History catalog transaction and identity.

/// A file system whose reads and renames can be held or failed.
#[derive(Default)]
struct GatedFileSystem {
    read_gate: RefCell<Option<tokio::sync::oneshot::Receiver<()>>>,
    rename_gate: RefCell<Option<tokio::sync::oneshot::Receiver<()>>>,
    rename_failure: Cell<bool>,
    renames: Cell<usize>,
}

impl CatalogFileSystem for GatedFileSystem {
    fn read(&self, path: &Path) -> LocalBoxFuture<'static, std::io::Result<String>> {
        let gate = self.read_gate.borrow_mut().take();
        let path = path.to_path_buf();
        Box::pin(async move {
            let contents = std::fs::read_to_string(path);
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            contents
        })
    }
    fn rename(&self, from: &Path, to: &Path) -> LocalBoxFuture<'static, std::io::Result<()>> {
        self.renames.set(self.renames.get() + 1);
        let gate = self.rename_gate.borrow_mut().take();
        let fail = self.rename_failure.replace(false);
        let (from, to) = (from.to_path_buf(), to.to_path_buf());
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            if fail {
                return Err(std::io::Error::other("disk write failed"));
            }
            std::fs::rename(from, to)
        })
    }
}

fn gated(file_path: &Path) -> (AgentConversationCatalog, Rc<GatedFileSystem>) {
    let file_system = Rc::new(GatedFileSystem::default());
    let catalog = AgentConversationCatalog::new(CatalogOptions {
        file_path: file_path.to_path_buf(),
        file_system: Some(file_system.clone()),
        ..Default::default()
    })
    .unwrap();
    (catalog, file_system)
}

async fn settle() {
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

// ---------------------------------------------------------------------------
// Agent session repository durability boundary.

fn repository() -> (
    tempfile::TempDir,
    AgentSessionRepository,
    AgentConversationCatalog,
    EphemeralAgentSessionCache,
) {
    let directory = tempfile::tempdir().unwrap();
    let catalog = open(&directory.path().join("catalog.json"));
    let cache = EphemeralAgentSessionCache::new(None, None, None);
    let repository = AgentSessionRepository::new(cache.clone(), catalog.clone());
    (directory, repository, catalog, cache)
}

fn session(session_id: &str) -> Value {
    json!({
        "sessionId": session_id,
        "workspaceRoot": "/workspace",
        "runtimeId": "codex",
        "providerSessionId": format!("native-{session_id}"),
        "title": "Conversation",
        "createdAt": "2026-09-01T00:00:00.000Z",
        "updatedAt": "2026-09-01T00:00:00.000Z",
    })
}
