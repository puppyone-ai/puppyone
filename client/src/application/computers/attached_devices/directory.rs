//! Client ingress for optional Cloud metadata. Reject bad children individually,
//! preserving the host and the distinction between an absent and empty catalog.
use super::{Adapter, AttachedDevices, Attachment};
use crate::application::computers::{Device, MachineRegistry};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

pub(in crate::application::computers) fn deserialize<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<Attachment>>, D::Error> {
    Ok(Value::deserialize(d)?.as_array().map(|items| {
        items
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect()
    }))
}

pub(in crate::application::computers) fn normalize(host: &mut Device) {
    if host.managed_by.is_some() {
        host.attachments = None;
        return;
    }
    if let Some(items) = &mut host.attachments {
        let mut ids = HashSet::new();
        let mut apple = false;
        items.retain(|item| {
            item.valid_on(&host.platform)
                && ids.insert(item.id)
                && (item.adapter != Adapter::AppleMirroring || !std::mem::replace(&mut apple, true))
        });
    }
}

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
