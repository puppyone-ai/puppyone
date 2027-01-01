//! Directory metadata only. Neither a Server identity nor an input grant.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Hash)]
#[serde(transparent)]
pub struct AttachmentId(pub Uuid);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Phone,
    Tablet,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Adapter {
    AppleMirroring,
    Adb,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub id: AttachmentId,
    pub kind: Kind,
    pub adapter: Adapter,
    pub name: String,
}

impl Adapter {
    /// A kind describes the hardware. The adapter decides which hosts can serve it.
    pub fn supports(self, platform: &str, kind: Kind) -> bool {
        match self {
            Self::AppleMirroring => platform == "darwin" && kind == Kind::Phone,
            Self::Adb => matches!(platform, "darwin" | "win32" | "linux"),
        }
    }
}

impl Attachment {
    pub fn valid_metadata(&self) -> bool {
        !self.id.0.is_nil()
            && !self.name.trim().is_empty()
            && !self.name.chars().any(char::is_control)
            && self.name.chars().count() <= 80
    }

    /// The platform is the executing computer's, independent of the viewer.
    pub fn valid_on(&self, platform: &str) -> bool {
        self.valid_metadata() && self.adapter.supports(platform, self.kind)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Add,
    Remove,
}

/// Sent over authenticated local IPC. The Server supplies its own signing
/// key and timestamp. No caller may provide a route or arbitrary proof text.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AttachmentChange {
    pub registration: Uuid,
    pub attachment: Attachment,
    pub action: Action,
}
