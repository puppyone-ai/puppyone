//! What this computer last learned about each local Agent: its models and
//! whether it needs the person to sign in. Kept on disk, so the first screen
//! shows it at once without starting any Agent.
//!
//! The first local launcher warms just its selected Agent. A menu opening
//! joins that check. Neither operation signs the user in or opens a chat.
use crate::agent::contract::dto::RuntimeInspection;
use futures_util::future::LocalBoxFuture;
use gpui::{App, AppContext, Context, Entity, Global};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// How long a ready model list is trusted before opening the menu checks it
/// again (quietly, with the list still shown).
pub(crate) const FRESH_MS: i64 = 6 * 60 * 60 * 1000;
/// The book's file under the data directory.
const FILE: &str = "agent-runtime/agent-models.v1.json";
const VERSION: u32 = 1;

/// What the last check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Access {
    /// Ready, with its models.
    Ready,
    /// The Agent needs the person to sign in (again) before it can be used.
    NeedsSignIn,
    /// The Agent could not be used for another reason (see the message).
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    access: Access,
    #[serde(default)]
    message: String,
    /// `clock::now_ms()` of the check; 0 once marked stale.
    checked_at: i64,
    /// Models, efforts and modes from the last check that found it ready.
    #[serde(default)]
    inspection: Option<RuntimeInspection>,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    agents: HashMap<String, Entry>,
}

/// A check the caller has prepared: the host's answer for one runtime.
pub(crate) type Check = LocalBoxFuture<'static, Result<RuntimeInspection, String>>;

pub(crate) struct ModelBook {
    /// `None` keeps the book in memory (tests).
    path: Option<PathBuf>,
    entries: HashMap<String, Entry>,
    checking: HashSet<String>,
    generation: u64,
    startup_claimed: bool,
}

struct Shared(Entity<ModelBook>);
impl Global for Shared {}

/// The App's one book, read from disk the first time it is asked for.
pub(crate) fn agent_model_book(cx: &mut App) -> Entity<ModelBook> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    #[cfg(not(test))]
    let path = Some(crate::platform::data_dir().join(FILE));
    #[cfg(test)]
    let path = None;
    let book = cx.new(|_| ModelBook::open(path));
    cx.set_global(Shared(book.clone()));
    book
}

impl ModelBook {
    /// The book at `path` (unreadable or older files start empty).
    pub(crate) fn open(path: Option<PathBuf>) -> Self {
        let mut entries = path
            .as_deref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
            .filter(|stored| stored.version == VERSION)
            .map(|stored| stored.agents)
            .unwrap_or_default();
        // Earlier clients could persist the first provider under the name
        // of a missing provider. Do not display those models even briefly.
        entries.retain(|id, entry| {
            entry.inspection.as_ref().is_none_or(|data| matches_runtime(data, id))
        });
        Self {
            path,
            entries,
            checking: HashSet::new(),
            generation: 0,
            startup_claimed: false,
        }
    }

    /// What the last check of `runtime` found, if it was ever checked.
    pub(crate) fn access(&self, runtime: &str) -> Option<Access> {
        self.entries.get(runtime).map(|e| e.access)
    }

    /// Why `runtime` is not ready, in the Agent's own words.
    #[cfg(test)]
    pub(crate) fn message(&self, runtime: &str) -> Option<&str> {
        self.entries
            .get(runtime)
            .map(|e| e.message.as_str())
            .filter(|m| !m.is_empty())
    }

    /// `runtime`'s models from its last ready check, while it is ready.
    pub(crate) fn models(&self, runtime: &str) -> Option<&RuntimeInspection> {
        self.entries
            .get(runtime)
            .filter(|e| e.access == Access::Ready)
            .and_then(|e| e.inspection.as_ref())
    }

    pub(crate) fn needs_sign_in(&self, runtime: &str) -> bool {
        self.access(runtime) == Some(Access::NeedsSignIn)
    }

    pub(crate) fn is_checking(&self, runtime: &str) -> bool {
        self.checking.contains(runtime)
    }

    /// Whether opening the menu should check `runtime`: never checked, not
    /// ready last time, or ready longer ago than [`FRESH_MS`].
    pub(crate) fn wants_check(&self, runtime: &str, now: i64) -> bool {
        if self.is_checking(runtime) {
            return false;
        }
        match self.entries.get(runtime) {
            None => true,
            Some(entry) => entry.access != Access::Ready
                || entry.checked_at <= 0
                || !(0..FRESH_MS).contains(&now.saturating_sub(entry.checked_at)),
        }
    }

    /// Shared by all windows. A foreground check also covers startup.
    pub(crate) fn claim_startup(&mut self, runtime: &str) -> bool {
        if self.startup_claimed || self.needs_sign_in(runtime) || self.is_checking(runtime) {
            return false;
        }
        self.startup_claimed = true;
        true
    }

    /// Runs `call` for `runtime` unless one is already running, and records
    /// what it finds.
    pub(crate) fn check(&mut self, runtime: String, call: Check, background: bool, cx: &mut Context<Self>) {
        if !self.checking.insert(runtime.clone()) {
            return;
        }
        self.startup_claimed = true;
        let generation = self.generation;
        cx.notify();
        cx.spawn(async move |book, cx| {
            let result = call.await;
            let _ = book.update(cx, |book, cx| {
                if book.generation != generation {
                    return;
                }
                book.checking.remove(&runtime);
                // A transport error during startup says nothing about the
                // saved models or access. A signed-out response is authoritative.
                if background && result.is_err() {
                    cx.notify();
                    return;
                }
                book.record(&runtime, result, cx);
            });
        })
        .detach();
    }

    /// Records a check's result: a ready runtime keeps its models; one that
    /// needs a sign-in, or failed, keeps the models it last had for when it
    /// is ready again.
    pub(crate) fn record(
        &mut self,
        runtime: &str,
        result: Result<RuntimeInspection, String>,
        cx: &mut Context<Self>,
    ) {
        let now = crate::clock::now_ms();
        let previous = self.entries.get(runtime).and_then(|e| e.inspection.clone());
        // An answer about another Agent is no answer about this one: its
        // models never go under this Agent's name.
        let result = result.and_then(|inspection| {
            if matches_runtime(&inspection, runtime) {
                Ok(inspection)
            } else {
                Err(String::new())
            }
        });
        let entry = match result {
            Ok(inspection) => classify(inspection, previous, now),
            Err(message) => Entry {
                access: Access::Unavailable,
                message,
                checked_at: now,
                inspection: previous,
            },
        };
        if self.entries.get(runtime) != Some(&entry) {
            self.entries.insert(runtime.to_owned(), entry);
            self.save();
        }
        cx.notify();
    }

    /// Something every Agent's models depend on changed (model connections,
    /// an explicit rescan): the next menu opening checks again.
    pub(crate) fn mark_stale(&mut self, cx: &mut Context<Self>) {
        // Invalidate in-flight answers as well as already persisted entries.
        self.generation = self.generation.wrapping_add(1);
        let mut changed = !self.checking.is_empty();
        self.checking.clear();
        for entry in self.entries.values_mut() {
            if entry.checked_at != 0 {
                entry.checked_at = 0;
                changed = true;
            }
        }
        if changed {
            self.save();
            cx.notify();
        }
    }

    fn save(&self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let stored = Stored {
            version: VERSION,
            agents: self.entries.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&stored) {
            let _ = write_replacing(path, &bytes);
        }
    }
}

fn matches_runtime(data: &RuntimeInspection, id: &str) -> bool {
    data.selected_runtime_id.as_deref().is_none_or(|name| name == id)
        && data.runtime.as_ref().is_none_or(|runtime| runtime.id == id)
        && data.readiness.as_ref().and_then(|r| r.runtime_id.as_deref())
            .is_none_or(|name| name == id)
}

/// Classifies the host's answer for one runtime. Only what the menu and the
/// composer show is kept: the catalog of every runtime, slash commands and
/// warnings are dropped.
fn classify(inspection: RuntimeInspection, previous: Option<RuntimeInspection>, now: i64) -> Entry {
    let readiness = inspection.readiness.as_ref();
    let status = readiness.map_or("ready", |r| r.status.as_str());
    let code = readiness.map_or("", |r| r.code.as_str());
    let message = readiness.map(|r| r.message.clone()).unwrap_or_default();
    if matches!(code, "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED") {
        return Entry {
            access: Access::NeedsSignIn,
            message,
            checked_at: now,
            inspection: previous,
        };
    }
    if status != "ready" {
        return Entry {
            access: Access::Unavailable,
            message,
            checked_at: now,
            inspection: previous,
        };
    }
    let mut kept = inspection;
    kept.runtimes = None;
    kept.commands = None;
    kept.warnings = Vec::new();
    Entry {
        access: Access::Ready,
        message: String::new(),
        checked_at: now,
        inspection: Some(kept),
    }
}

/// Writes `bytes` beside `path` and renames it into place, so a crash never
/// leaves half a file.
fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/component/po_app/local_agents/model_book.rs"]
mod component_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/po_app/local_agents/model_book.rs"]
mod integration_tests;
