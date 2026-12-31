//! Scope for stored entries and a shorter-lived target for rendered controls.
use crate::features::cloud::account;
use gpui::App;
use po_client::application::computers::attached_devices::AttachmentId;
use uuid::Uuid;

/// Compare again at dispatch. A newly logged-in owner can reuse the same
/// attachment ID, but a click queued in the previous login must not follow it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct PreviewTarget {
    id: AttachmentId,
    login: Option<(Uuid, u64)>,
}

/// The entry and its last picture belong to one local profile and account.
/// The preview has the narrower lifetime of this window and login.
#[derive(PartialEq, Eq)]
pub(in crate::app::right_sidebar) enum AttachmentOwner {
    Local,
    Account(po_client::cloud_access::account::model::Binding),
}

impl AttachmentOwner {
    pub(in crate::app::right_sidebar) fn current(cx: &App) -> Option<Self> {
        use po_client::cloud_access::account::Status;
        if let Some((_, binding)) = account::broker_and_binding(cx) {
            return Some(Self::Account(binding));
        }
        // Never fall back to the signed-out entry while a login is resolving.
        (!account::available(cx) || account::status(cx) == Some(Status::SignedOut))
            .then_some(Self::Local)
    }

    pub(in crate::app::right_sidebar) fn storage_key(&self) -> String {
        match self {
            Self::Local => "local".into(),
            Self::Account(binding) => po_client::application::computers::commands::account_key(
                binding.environment.api(),
                &binding.user,
            ),
        }
    }

    pub(in crate::app::right_sidebar) fn target(&self, id: AttachmentId) -> PreviewTarget {
        PreviewTarget {
            id,
            login: match self {
                Self::Local => None,
                Self::Account(binding) => Some((binding.instance, binding.epoch)),
            },
        }
    }
}
