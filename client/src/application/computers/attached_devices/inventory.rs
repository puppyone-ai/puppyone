//! Local profile CRUD. One active row per source within a deployment and account.
use super::*;

impl AttachedDevices {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn list(&self, scope: &str) -> impl Iterator<Item = &Attachment> {
        self.0
            .get(scope)
            .into_iter()
            .flatten()
            .filter(|row| !row.removed && row.source.matches(&row.item))
            .map(|row| &row.item)
    }

    pub fn resolve(&self, scope: &str, id: AttachmentId) -> Option<Source> {
        self.0
            .get(scope)?
            .iter()
            .find(|row| !row.removed && row.item.id == id && row.source.matches(&row.item))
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
        if scope.is_empty() || !item.adapter.supports(platform, kind) || !source.matches(&item) {
            return None;
        }
        let rows = self.0.entry(scope.into()).or_default();
        if let Some(row) = rows.iter().find(|r| !r.removed && r.source == source) {
            return (row.item.kind == kind && source.matches(&row.item)).then_some(row.item.id);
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
}
