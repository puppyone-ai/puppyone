//! Publish changes only under the enrollment they were pinned to.
//! Neither the local source handle nor live transport state leaves this profile.
use super::*;

impl AttachedDevices {
    /// Pin before sending. Never replay a change under a replacement enrollment.
    /// On recovery only the single OS-managed slot is unambiguous. An ADB
    /// entry from the directory alone cannot recover its local pairing.
    pub fn reconcile(&mut self, scope: &str, registration: Uuid, remote: &[Attachment]) {
        if registration.is_nil() || scope.is_empty() || scope == "local" {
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
            .filter(|row| {
                row.registration == Some(registration)
                    && row.source.matches(&row.item)
                    && (row.removed || !row.published)
            })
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
