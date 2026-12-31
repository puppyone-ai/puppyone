//! The device directory owns durable identities. A directory entry cannot open a
//! screen, select an ADB endpoint, or grant input. Sessions stay on the owning host.
pub(super) mod catalog;
mod inventory;
mod projection;
mod source;
mod sync;

pub use po_contracts::attached_devices::{
    Action, Adapter, Attachment, AttachmentChange, AttachmentId, Kind,
};
pub use projection::{ListedAttachment, Origin};
use serde::{Deserialize, Serialize};
pub use source::Source;
use std::collections::BTreeMap;
use uuid::Uuid;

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

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/attached_devices.rs"]
mod unit_tests;
