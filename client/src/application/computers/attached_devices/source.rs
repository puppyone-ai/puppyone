//! Local identity only. One system-selected Apple slot or one opaque ADB binding.
//! USB and Wi-Fi endpoints can change during a binding's lifetime.
use super::{Adapter, Attachment, Kind};
use serde::{Deserialize, Serialize};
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
    pub(super) fn adapter(self) -> Adapter {
        match self {
            Self::AppleMirroring => Adapter::AppleMirroring,
            Self::Adb(_) => Adapter::Adb,
        }
    }

    pub(super) fn matches(self, item: &Attachment) -> bool {
        self.adapter() == item.adapter
            && item.valid_metadata()
            && match self {
                Self::AppleMirroring => item.kind == Kind::Phone,
                Self::Adb(binding) => !binding.is_nil(),
            }
    }
}
