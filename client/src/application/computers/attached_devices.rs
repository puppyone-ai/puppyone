//! Local profile inventory. Scopes identify the deployment and account, not
//! the login epoch. Only AttachmentChange can cross the Server boundary.
pub use po_contracts::attached_devices::{
    Action, Adapter, Attachment, AttachmentChange, AttachmentId, Kind,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Local adapter selector. ADB must supply a stable opaque handle after
/// pairing, never a list index, display name or transient transport address.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    AppleMirroring,
    Adb(Uuid),
}

impl Source {
    fn adapter(self) -> Adapter {
        match self {
            Self::AppleMirroring => Adapter::AppleMirroring,
            Self::Adb(_) => Adapter::Adb,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
struct Entry {
    source: Source,
    item: Attachment,
    registration: Option<Uuid>,
    published: bool,
    removed: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(transparent)]
pub struct AttachedDevices(BTreeMap<String, Vec<Entry>>);

impl AttachedDevices {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn list(&self, scope: &str) -> impl Iterator<Item = &Attachment> {
        self.0
            .get(scope)
            .into_iter()
            .flatten()
            .filter(|row| !row.removed && row.source.adapter() == row.item.adapter)
            .map(|row| &row.item)
    }

    pub fn resolve(&self, scope: &str, id: AttachmentId) -> Option<Source> {
        self.0
            .get(scope)?
            .iter()
            .find(|row| {
                !row.removed && row.item.id == id && row.source.adapter() == row.item.adapter
            })
            .map(|row| row.source)
    }

    pub fn apple(&self, scope: &str) -> Option<AttachmentId> {
        self.list(scope)
            .find(|a| a.adapter == Adapter::AppleMirroring && a.valid_on("darwin"))
            .map(|a| a.id)
    }

    pub fn add(
        &mut self,
        scope: &str,
        platform: &str,
        source: Source,
        kind: Kind,
        name: &str,
    ) -> Option<AttachmentId> {
        let item = Attachment {
            id: AttachmentId(Uuid::new_v4()),
            kind,
            name: name.trim().to_owned(),
            adapter: source.adapter(),
        };
        if scope.is_empty()
            || !item.valid_on(platform)
            || matches!(source, Source::Adb(id) if id.is_nil())
        {
            return None;
        }
        let rows = self.0.entry(scope.into()).or_default();
        if let Some(row) = rows.iter().find(|r| !r.removed && r.source == source) {
            return Some(row.item.id);
        }
        let id = item.id;
        rows.push(Entry {
            source,
            item,
            registration: None,
            published: false,
            removed: false,
        });
        Some(id)
    }

    pub fn remove(&mut self, scope: &str, id: AttachmentId) {
        if let Some(rows) = self.0.get_mut(scope) {
            rows.retain_mut(|row| {
                if row.item.id != id {
                    return true;
                }
                row.removed = true;
                // A write may already be in flight. Persist the removal until
                // the Server acknowledges it, even if the add reply was lost.
                row.registration.is_some()
            });
            if rows.is_empty() {
                self.0.remove(scope);
            }
        }
    }

    /// Pin before sending. Never replay a change under a replacement enrollment.
    /// On recovery only the single OS-managed slot is unambiguous. An ADB
    /// entry from the directory alone cannot recover its local pairing.
    pub fn reconcile(&mut self, scope: &str, registration: Uuid, remote: &[Attachment]) {
        if registration.is_nil() || scope == "local" {
            return;
        }
        if let Some(apple) = remote
            .iter()
            .find(|a| a.adapter == Adapter::AppleMirroring && a.valid_on("darwin"))
        {
            let rows = self.0.entry(scope.into()).or_default();
            if !rows.iter().any(|row| row.item.id == apple.id) {
                // A local-only upgrade may rediscover a slot already in PG.
                // Reuse its canonical ID before sending any pending change.
                let saved = Entry {
                    source: Source::AppleMirroring,
                    item: apple.clone(),
                    registration: Some(registration),
                    published: true,
                    removed: false,
                };
                match rows
                    .iter_mut()
                    .find(|row| !row.removed && row.source == Source::AppleMirroring)
                {
                    Some(row) if row.registration.is_none() => *row = saved,
                    None => rows.push(saved),
                    _ => {}
                }
            }
        }
        if let Some(rows) = self.0.get_mut(scope) {
            for row in rows {
                if row.registration.is_none() {
                    row.registration = Some(registration);
                }
            }
        }
    }

    pub fn pending(&self, scope: &str, registration: Uuid) -> Vec<AttachmentChange> {
        let mut changes: Vec<_> = self
            .0
            .get(scope)
            .into_iter()
            .flatten()
            .filter(|row| row.registration == Some(registration) && (row.removed || !row.published))
            .map(|row| AttachmentChange {
                registration,
                attachment: row.item.clone(),
                action: if row.removed {
                    Action::Remove
                } else {
                    Action::Add
                },
            })
            .collect();
        changes.sort_by_key(|change| change.action == Action::Add);
        changes
    }

    pub fn acknowledge(&mut self, scope: &str, change: &AttachmentChange, removed: bool) {
        if let Some(rows) = self.0.get_mut(scope) {
            rows.retain_mut(|row| {
                if row.registration != Some(change.registration) || row.item != change.attachment {
                    return true;
                }
                if removed {
                    return false;
                }
                if change.action == Action::Add {
                    row.published = true;
                }
                true
            });
            if rows.is_empty() {
                self.0.remove(scope);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/application/computers/attached_devices.rs"]
mod unit_tests;
