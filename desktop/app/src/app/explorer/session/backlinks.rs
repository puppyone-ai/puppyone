//! The workspace's backlinks, kept by the session beside the listing they
//! are read from (`workspace_files.rs`): for each kept project, which of
//! its Markdown and CSV documents link to which, and where
//! ([`BacklinkIndex`]).
//!
//! The index is built on the background executor, reading sources through
//! the workspace's own provider (`Workspace::read`), and kept up to date
//! without reading everything again:
//!
//! - a new listing (after a watcher burst, a file operation, a visibility
//!   change) re-reads only the sources whose size or modification time
//!   changed, moves the parse of a moved file with it, and re-resolves every
//!   link against the listing's index (a rename, a new or a deleted target);
//! - a save hands its text over directly ([`ExplorerSession::backlink_source_saved`]).
//!
//! A build that is running is never restarted: a later request waits for it
//! and runs once after it, with everything asked for meanwhile. Each kept
//! project keeps its own index; a project the window no longer keeps drops
//! it with its listing. Consumers read [`ExplorerSession::backlinks`] and
//! refresh on [`SessionEvent::BacklinksChanged`].
use super::{ExplorerSession, SessionEvent};
use crate::file_bench::navigation::{
    BacklinkIndex, ReferenceIndex,
    backlinks::{self, SourceCache},
};
use crate::workspace::Workspace;
use gpui::{Context, Task};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Every kept project's backlinks, by workspace key.
#[derive(Default)]
pub(super) struct Backlinks {
    pub(super) by_owner: HashMap<String, ProjectBacklinks>,
}

#[derive(Default)]
pub(super) struct ProjectBacklinks {
    /// The last index built.
    index: Option<Arc<BacklinkIndex>>,
    /// The build under way.
    building: Option<Building>,
    /// Another build was asked for while one ran.
    again: bool,
    /// Saved texts the next build takes instead of reading the file.
    saved: HashMap<String, String>,
    /// The reference index the last build resolved against.
    resolved_against: Option<Arc<ReferenceIndex>>,
}

/// A build under way: dropping it stops the reading.
struct Building {
    _task: Task<()>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Building {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What the backlinks of a project are right now.
#[derive(Clone, Default)]
pub struct BacklinkState {
    /// The last index built (`None` before the first).
    pub index: Option<Arc<BacklinkIndex>>,
    /// A build (or the listing it waits for) is under way: what the index
    /// says may change.
    pub building: bool,
}

impl ExplorerSession {
    /// `workspace`'s backlinks (`None` for a project the window does not
    /// keep, or before its files were first listed).
    pub fn backlinks(&self, workspace: &Workspace) -> Option<BacklinkState> {
        let owner = Self::workspace_key(workspace);
        let project = self.backlinks.by_owner.get(&owner);
        let listing = self.listing_pending(&owner);
        if project.is_none() && !listing {
            return None;
        }
        Some(BacklinkState {
            index: project.and_then(|p| p.index.clone()),
            building: listing || project.is_some_and(|p| p.building.is_some() || p.again),
        })
    }

    /// A document of `workspace` was saved with `text`: its links are read
    /// from the text, without reading the file.
    pub fn backlink_source_saved(
        &mut self,
        workspace: &Arc<Workspace>,
        path: &Path,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let path = path.to_string_lossy().replace('\\', "/");
        if backlinks::SourceFormat::of(&path).is_none()
            || text.len() as u64 > backlinks::MAX_SOURCE_BYTES
        {
            return;
        }
        let owner = Self::workspace_key(workspace);
        let Some(project) = self.backlinks.by_owner.get_mut(&owner) else {
            return;
        };
        // The same content as last read: nothing changes.
        let unchanged = project.index.as_ref().is_some_and(|index| {
            index
                .sources()
                .get(&path)
                .is_some_and(|cached| cached.hash == backlinks::content_hash(text))
        });
        if unchanged {
            return;
        }
        project.saved.insert(path, text.to_owned());
        self.rebuild_backlinks(workspace.clone(), cx);
    }

    /// What links resolve to changed (the tree shows a file the listing
    /// has not seen, or no longer shows one): resolve the backlinks again,
    /// unless they already were against the same index.
    pub(super) fn backlinks_follow_references(
        &mut self,
        workspace: &Arc<Workspace>,
        cx: &mut Context<Self>,
    ) {
        let owner = Self::workspace_key(workspace);
        let Some(project) = self.backlinks.by_owner.get(&owner) else {
            return;
        };
        let resolved = project.resolved_against.clone();
        let Some(index) = self
            .reference_context(workspace, Path::new(""))
            .map(|context| context.index)
        else {
            return;
        };
        if resolved.is_none_or(|resolved| !Arc::ptr_eq(&resolved, &index)) {
            self.rebuild_backlinks(workspace.clone(), cx);
        }
    }

    /// Projects the window no longer keeps drop their backlinks.
    pub(super) fn retain_backlinks(&mut self, owner: &str) {
        let retained = &self.retained;
        self.backlinks
            .by_owner
            .retain(|key, _| key == owner || retained.contains_key(key));
    }

    /// Build `workspace`'s backlinks again from its current listing: at once,
    /// or after the build under way.
    pub(super) fn rebuild_backlinks(&mut self, workspace: Arc<Workspace>, cx: &mut Context<Self>) {
        let owner = Self::workspace_key(&workspace);
        let Some(files) = self.workspace_files(&workspace) else {
            return;
        };
        // The index links resolve against (the listing with the files the
        // tree shows that it has not seen yet).
        let Some(index) = self
            .reference_context(&workspace, Path::new(""))
            .map(|context| context.index)
        else {
            return;
        };
        let project = self.backlinks.by_owner.entry(owner.clone()).or_default();
        if project.building.is_some() {
            project.again = true;
            return;
        }
        project.again = false;
        project.resolved_against = Some(index.clone());
        let previous: Arc<SourceCache> = project
            .index
            .as_ref()
            .map(|index| index.sources().clone())
            .unwrap_or_default();
        let saved = std::mem::take(&mut project.saved);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        let reader = workspace.clone();
        let task = cx.spawn(async move |this, cx| {
            let build = cx.background_executor().spawn(async move {
                let stale: HashSet<String> = saved.keys().cloned().collect();
                let (sources, truncated) = backlinks::refresh(
                    &previous,
                    &files,
                    &stale,
                    |path| match saved.get(path) {
                        Some(text) => Some(text.clone()),
                        None => reader.read(Path::new(path)).ok().map(|d| d.text),
                    },
                    || cancelled.load(Ordering::Relaxed),
                )?;
                Some(BacklinkIndex::resolve(Arc::new(sources), &index, truncated))
            });
            let built = build.await;
            let _ = this.update(cx, |s, cx| {
                let Some(project) = s.backlinks.by_owner.get_mut(&owner) else {
                    return;
                };
                project.building = None;
                if let Some(built) = built {
                    project.index = Some(Arc::new(built));
                }
                if project.again || !project.saved.is_empty() {
                    s.rebuild_backlinks(workspace, cx);
                }
                cx.emit(SessionEvent::BacklinksChanged);
                cx.notify();
            });
        });
        project.building = Some(Building {
            _task: task,
            cancel,
        });
    }
}
