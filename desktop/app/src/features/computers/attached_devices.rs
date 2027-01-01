//! Scope for stored entries and a shorter-lived target for rendered controls.
use crate::features::cloud::account;
use crate::features::{flags::iphone_mirroring_enabled, settings::PreferencesStore};
use gpui::{App, Entity};
use po_client::application::computers::attached_devices::{AttachmentId, Source};
use uuid::Uuid;

/// Compare again at dispatch. A newly logged-in owner can reuse the same
/// attachment ID, but a click queued in the previous login must not follow it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PreviewTarget {
    pub(crate) id: AttachmentId,
    pub(crate) source: Source,
    login: Option<(Uuid, u64)>,
}

/// The entry and its last picture belong to one local profile and account.
/// The preview has the narrower lifetime of this window and login.
#[derive(PartialEq, Eq)]
pub(crate) enum AttachmentOwner {
    Local,
    Account(po_client::cloud_access::account::model::Binding),
}

impl AttachmentOwner {
    pub(crate) fn current(cx: &App) -> Option<Self> {
        use po_client::cloud_access::account::Status;
        if let Some((_, binding)) = account::broker_and_binding(cx) {
            return Some(Self::Account(binding));
        }
        // Never fall back to the signed-out entry while a login is resolving.
        (!account::available(cx) || account::status(cx) == Some(Status::SignedOut))
            .then_some(Self::Local)
    }

    pub(crate) fn storage_key(&self) -> String {
        match self {
            Self::Local => "local".into(),
            Self::Account(binding) => po_client::application::computers::commands::account_key(
                binding.environment.api(),
                &binding.user,
            ),
        }
    }

    pub(crate) fn target(&self, id: AttachmentId, source: Source) -> PreviewTarget {
        PreviewTarget {
            id,
            source,
            login: match self {
                Self::Local => None,
                Self::Account(binding) => Some((binding.instance, binding.epoch)),
            },
        }
    }
}

pub(crate) fn saved_phone(
    preferences: &Entity<PreferencesStore>,
    cx: &App,
) -> Option<(AttachmentOwner, AttachmentId)> {
    if !iphone_mirroring_enabled(preferences, cx) {
        return None;
    }
    let owner = AttachmentOwner::current(cx)?;
    let id = preferences
        .read(cx)
        .state
        .attached_devices
        .apple(&owner.storage_key())?;
    Some((owner, id))
}

impl PreviewTarget {
    pub(crate) fn valid(self, preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
        let Some(owner) = AttachmentOwner::current(cx) else {
            return false;
        };
        owner.target(self.id, self.source) == self
            && preferences
                .read(cx)
                .state
                .attached_devices
                .resolve(&owner.storage_key(), self.id)
                == Some(self.source)
    }

    pub(crate) fn apple(self) -> bool {
        self.source == Source::AppleMirroring
    }
}

pub(crate) fn add_android(
    preferences: &Entity<PreferencesStore>,
    device: &crate::platform::attached_devices::adb::Device,
    cx: &mut App,
) -> Option<PreviewTarget> {
    use crate::platform::os::Os;
    use po_client::application::computers::attached_devices::Kind;
    if device.ambiguous {
        return None;
    }
    let owner = AttachmentOwner::current(cx)?;
    let scope = owner.storage_key();
    let source = Source::Adb(device.binding);
    let platform = match crate::platform::conventions::Conventions::current().os {
        Os::Macos => "darwin",
        Os::Windows => "win32",
        Os::Linux => "linux",
        _ => return None,
    };
    let mut id = None;
    preferences.update(cx, |p, cx| {
        p.change(
            |p| {
                let book = &mut p.attached_devices;
                let existing = book
                    .list(&scope)
                    .find(|d| book.resolve(&scope, d.id) == Some(source))
                    .map(|d| d.id);
                let kind = if device.tablet {
                    Kind::Tablet
                } else {
                    Kind::Phone
                };
                id = existing.or_else(|| book.add(&scope, platform, source, kind, &device.name));
            },
            cx,
        )
    });
    id.map(|id| owner.target(id, source))
}

pub(crate) fn android_error(reason: crate::platform::attached_devices::adb::Error) -> &'static str {
    use crate::platform::attached_devices::adb::{Error, Unavailable};
    match reason {
        Error::MissingTools => "ade.android.missing",
        Error::InvalidAddress | Error::InvalidCode => "ade.android.invalid",
        Error::Pair | Error::Connect => "ade.android.failed",
        Error::Device(Unavailable::Ambiguous) => "ade.android.ambiguous",
        Error::Device(Unavailable::Unauthorized) => "ade.android.authorize",
        Error::Device(_) => "ade.android.offline",
        Error::Input | Error::Capture | Error::Server => "ade.android.error",
    }
}
