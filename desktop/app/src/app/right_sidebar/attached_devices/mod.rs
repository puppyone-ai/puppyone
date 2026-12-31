//! Presentation shared by the wall, compact tiles and Home. A catalog
//! attachment cannot dispatch input to the viewing computer.
mod owner;

use super::RightSidebar;
use crate::{
    features::computers,
    localization::{t, tf},
};
use gpui::App;
pub(super) use owner::{AttachmentOwner, PreviewTarget};
use po_client::application::computers::attached_devices::{Adapter, Attachment, Kind, Origin};

pub(in crate::app) struct AttachedCard {
    pub key: String,
    pub name: String,
    pub note: String,
    pub kind: Kind,
    adapter: Adapter,
    pub local_preview: Option<PreviewTarget>,
}

impl AttachedCard {
    /// The mark of the system it runs, when that is known.
    pub(in crate::app) fn system(&self) -> Option<&'static str> {
        (self.adapter == Adapter::AppleMirroring).then_some("os-apple")
    }

    fn saved(host: &str, label: &str, item: &Attachment) -> Self {
        Self {
            key: format!("attached-{host}-{}", item.id.0),
            name: item.name.clone(),
            note: tf("ade.computers.attachedOn", &[("name", label.into())]),
            kind: item.kind,
            adapter: item.adapter,
            local_preview: None,
        }
    }
}

impl RightSidebar {
    pub(in crate::app) fn preview_target(&self, cx: &App) -> Option<PreviewTarget> {
        self.context_drawer.read(cx).phone_target(cx)
    }

    pub(in crate::app) fn attached_cards(&self, cx: &App) -> Vec<AttachedCard> {
        let mut cards = Vec::new();
        // Only an actual local preview can activate the Apple slot. A saved
        // row alone cannot create one, even after a reinstall or account switch.
        if let Some(target) = self.preview_target(cx) {
            cards.push(AttachedCard {
                key: "phone".into(),
                name: "iPhone".into(),
                note: t("ade.computers.phoneNote").into(),
                kind: Kind::Phone,
                adapter: Adapter::AppleMirroring,
                local_preview: Some(target),
            });
        }
        let Some(owner) = AttachmentOwner::current(cx) else {
            return cards;
        };
        let directory = computers::current(cx);
        let book = &self.preferences.read(cx).state.attached_devices;
        let label = computers::this_machine_label();
        for entry in book.directory(&owner.storage_key(), directory.map(|d| d.registry())) {
            let item = entry.item;
            match entry.origin {
                Origin::Local | Origin::LocalCatalog => {
                    if item.adapter != Adapter::AppleMirroring {
                        cards.push(AttachedCard::saved("local", label, item));
                    }
                }
                Origin::Peer(host) => {
                    if let Some(directory) = directory {
                        cards.push(AttachedCard::saved(
                            &host.id,
                            &directory.device_label(host),
                            item,
                        ));
                    }
                }
            }
        }
        cards
    }
}
