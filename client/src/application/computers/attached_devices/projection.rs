//! One read-only projection for all layouts. Metadata from a peer cannot be
//! mistaken for a local binding even when their attachment IDs are identical.
use super::{AttachedDevices, Attachment};
use crate::application::computers::{Device, MachineRegistry};
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub enum Origin<'a> {
    /// A local source exists. A session must still verify it at use time.
    Local,
    /// A saved entry for this computer without a matching local source.
    LocalCatalog,
    /// The resource belongs to this peer, regardless of its online status.
    Peer(&'a Device),
}

pub struct ListedAttachment<'a> {
    pub origin: Origin<'a>,
    pub item: &'a Attachment,
}

impl AttachedDevices {
    /// Keep the local order, then peers in registry order, then records known
    /// only to the local host's enrollment. Selection never starts a connection.
    pub fn directory<'a>(
        &'a self,
        scope: &str,
        registry: Option<&'a MachineRegistry>,
    ) -> Vec<ListedAttachment<'a>> {
        if scope.is_empty() {
            return Vec::new();
        }
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        for row in self.0.get(scope).into_iter().flatten() {
            // Include pending removals in deduplication. The prior Cloud
            // snapshot must not make an entry visible again while removing it.
            if seen.insert(row.item.id) && !row.removed && row.source.matches(&row.item) {
                entries.push(ListedAttachment {
                    origin: Origin::Local,
                    item: &row.item,
                });
            }
        }
        let Some(registry) = registry.filter(|_| scope != "local") else {
            return entries;
        };
        for host in registry.peers() {
            for item in host.attachments.iter().flatten() {
                entries.push(ListedAttachment {
                    origin: Origin::Peer(host),
                    item,
                });
            }
        }
        if let Some(host) = registry.this_registration() {
            for item in host.attachments.iter().flatten() {
                if seen.insert(item.id) {
                    entries.push(ListedAttachment {
                        origin: Origin::LocalCatalog,
                        item,
                    });
                }
            }
        }
        entries
    }
}
