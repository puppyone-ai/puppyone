//! The workspace's complete file listing, kept by the session beside the
//! tree it lists (the product's `listReferenceTargets`). The Explorer reads
//! folders lazily, so its tree alone does not know a file in a folder never
//! opened; links resolve against this listing instead, merged with the tree
//! so a file just created resolves before the listing is read again.
//!
//! The walk ([`WorkspaceFiles::crawl`]) reads folder by folder through the
//! workspace's own provider (`Workspace::list`, local, Cloud or another
//! computer alike) on the background executor, skips the heavy folders and
//! what the Explorer's visibility hides, and stops at
//! [`MAX_LISTED_ENTRIES`](crate::file_bench::navigation::MAX_LISTED_ENTRIES).
//! It is read when a project opens or is shown again, and again (after
//! [`RELIST_DELAY`] of quiet) when the directory subscription reports a
//! change, a file operation finishes, or the visibility changes. Each project
//! the window keeps keeps its listing, so a background project's documents
//! go on resolving against their own workspace.
//!
//! Consumers read [`ExplorerSession::workspace_files`] and refresh on
//! [`SessionEvent::ReferencesChanged`], which a newly read listing emits.
use super::{ExplorerSession, SessionEvent};
use crate::file_bench::navigation::WorkspaceFiles;
use crate::workspace::Workspace;
use gpui::{Context, Task};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long changes must settle before the listing is read again.
pub(super) const RELIST_DELAY: Duration = Duration::from_millis(400);

/// Every kept project's listing, by workspace key.
#[derive(Default)]
pub(super) struct Listings {
    by_owner: HashMap<String, Listing>,
}

#[derive(Default)]
struct Listing {
    /// The last listing read (a new read replaces it whole).
    files: Option<Arc<WorkspaceFiles>>,
    reading: Option<Reading>,
}

/// A listing read under way: dropping it stops the walk.
struct Reading {
    _task: Task<()>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl ExplorerSession {
    /// The listing of `workspace`'s files (`None` before it is first read,
    /// or for a project the window no longer keeps). Backlinks and `[[`
    /// completion read the same listing links resolve against.
    pub fn workspace_files(&self, workspace: &Workspace) -> Option<Arc<WorkspaceFiles>> {
        self.listings
            .by_owner
            .get(&Self::workspace_key(workspace))?
            .files
            .clone()
    }

    /// Whether `owner`'s listing is being read.
    pub(super) fn listing_pending(&self, owner: &str) -> bool {
        self.listings
            .by_owner
            .get(owner)
            .is_some_and(|listing| listing.reading.is_some())
    }

    /// Read the shown workspace's listing again, after `delay` of quiet
    /// (a newer request restarts the wait and stops an older walk).
    pub(super) fn relist(&mut self, delay: Option<Duration>, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.clone() else {
            return;
        };
        let owner = Self::workspace_key(&workspace);
        // Projects the window no longer keeps drop their listing (and the
        // backlinks read from it).
        let retained = &self.retained;
        self.listings
            .by_owner
            .retain(|key, _| *key == owner || retained.contains_key(key));
        self.retain_backlinks(&owner);
        let indexed = workspace.clone();
        let visibility = self.tree.visibility.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        let this_reading = cancel.clone();
        let key = owner.clone();
        let task = cx.spawn(async move |this, cx| {
            if let Some(delay) = delay {
                cx.background_executor().timer(delay).await;
            }
            let walk = cx.background_executor().spawn(async move {
                WorkspaceFiles::crawl(
                    |folder| workspace.list(folder),
                    |path| visibility.excluded(path),
                    || cancelled.load(Ordering::Relaxed),
                )
            });
            let files = walk.await;
            let _ = this.update(cx, |s, cx| {
                let Some(listing) = s.listings.by_owner.get_mut(&key) else {
                    return;
                };
                // This read is over, unless a newer one replaced it.
                if listing
                    .reading
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(&r.cancel, &this_reading))
                {
                    listing.reading = None;
                }
                let Some(files) = files else {
                    return;
                };
                listing.files = Some(Arc::new(files));
                cx.emit(SessionEvent::ReferencesChanged);
                s.rebuild_backlinks(indexed, cx);
            });
        });
        self.listings.by_owner.entry(owner).or_default().reading = Some(Reading {
            _task: task,
            cancel,
        });
    }
}
