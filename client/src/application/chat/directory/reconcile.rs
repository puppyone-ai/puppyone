//! Reconcile one admitted workspace at a time. A row belongs to a native
//! navigation stack, a session to its Server, and an admission to one exact
//! lifetime of a project or folder. None of the three is interchangeable.
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectoryStatus {
    Complete,
    Partial,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionAnchor {
    pub local_id: String,
    pub admission: String,
    pub session_id: Option<String>,
    pub open: bool,
    pub has_draft: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SessionPlacement {
    pub local_id: String,
    /// Index in the supplied page. None keeps the entire native row.
    pub index: Option<u32>,
    /// The open handle owns the transcript and activity. Directory summaries
    /// can still update ordering and the project a chat is displayed under.
    pub open: bool,
}

/// Return a stable, duplicate-free plan for the selected workspace only.
/// A malformed row cannot prove a previously visible session was deleted.
/// A revoked admission, however, is never retained even on partial reads.
pub fn reconcile(
    admission: &str,
    previous: &[SessionAnchor],
    listed: &[String],
    status: DirectoryStatus,
) -> Vec<SessionPlacement> {
    if admission.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut complete = status == DirectoryStatus::Complete;
    let mut current = HashMap::new();
    let mut staged = Vec::new();
    for row in previous {
        if row.admission != admission || row.local_id.is_empty() || !seen.insert(&row.local_id) {
            continue;
        }
        let Some(id) = row.session_id.as_deref() else {
            staged.push(row);
            continue;
        };
        if id.trim().is_empty() {
            // A malformed saved row must never turn into a new local draft.
            continue;
        }
        // A newly created chat and a directory read can race. Keep the
        // active handle, then the draft. Equal priority keeps native order.
        let slot = current.entry(id).or_insert(row);
        if (row.open, row.has_draft) > (slot.open, slot.has_draft) {
            *slot = row;
        }
    }
    let mut plan: Vec<_> = staged
        .into_iter()
        .map(|row| SessionPlacement {
            local_id: row.local_id.clone(),
            index: None,
            open: row.open,
        })
        .collect();
    let mut sessions = HashSet::new();
    if status == DirectoryStatus::Denied {
        // Withdraw even open Server rows. A never-submitted local draft
        // contains no directory data and can remain until the grant is lost.
        return plan;
    }
    for (index, session) in listed.iter().enumerate() {
        if session.trim().is_empty() || !sessions.insert(session.as_str()) {
            complete = false;
            continue;
        }
        let Ok(index) = u32::try_from(index) else {
            complete = false;
            break;
        };
        let old = current.remove(session.as_str());
        plan.push(SessionPlacement {
            local_id: old
                .map(|row| row.local_id.clone())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            index: Some(index),
            open: old.is_some_and(|row| row.open),
        });
    }
    // Keep undelivered local work and the active route until the user leaves.
    // Iterate previous rows, never the hash map, to keep equal times stable.
    for row in previous {
        if row.admission == admission
            && (!complete || row.open || row.has_draft)
            && let Some(id) = row.session_id.as_deref()
            && current
                .get(id)
                .is_some_and(|kept| kept.local_id == row.local_id)
        {
            current.remove(id);
            plan.push(SessionPlacement {
                local_id: row.local_id.clone(),
                index: None,
                open: row.open,
            });
        }
    }
    plan
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/directory/reconcile.rs"]
mod unit_tests;
