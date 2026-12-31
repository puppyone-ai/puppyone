//! The device directory owns durable identities. A directory entry cannot open a
//! screen, select an ADB endpoint, or grant input. Sessions stay on the owning host.
pub(super) mod directory;
mod inventory;
mod sync;

pub use directory::{ListedAttachment, Origin};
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

    fn matches(self, item: &Attachment) -> bool {
        self.adapter() == item.adapter
            && item.valid_metadata()
            && match self {
                Self::AppleMirroring => item.kind == Kind::Phone,
                Self::Adb(binding) => !binding.is_nil(),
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

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/attached_devices.rs"]
mod unit_tests;
