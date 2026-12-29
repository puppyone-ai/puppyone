//! Presentation shared by the wall, compact tiles and Home. A catalog
//! attachment cannot dispatch input to the viewing computer.
use super::RightSidebar;
use crate::{
    features::computers,
    localization::{t, tf},
};
use gpui::App;
use po_client::application::computers::attached_devices::{Adapter, Attachment, AttachmentId};

pub(in crate::app) struct AttachedCard {
    pub key: String,
    pub name: String,
    pub note: String,
    pub adapter: Adapter,
    pub local_preview: Option<AttachmentId>,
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
            adapter: item.adapter,
            local_preview: None,
        }
    }
}

impl RightSidebar {
    pub(in crate::app) fn preview_id(&self, cx: &App) -> Option<AttachmentId> {
        self.context_drawer.read(cx).phone_id(cx)
    }

    pub(in crate::app) fn attached_cards(&self, cx: &App) -> Vec<AttachedCard> {
        let mut cards = Vec::new();
        if let Some(id) = self.preview_id(cx) {
            cards.push(AttachedCard {
                key: "phone".into(),
                name: "iPhone".into(),
                note: t("ade.computers.phoneNote").into(),
                adapter: Adapter::AppleMirroring,
                local_preview: Some(id),
            });
        }
        let store = &self.preferences.read(cx).state;
        let Some(scope) = self.context_drawer.read(cx).attachment_scope(cx) else {
            return cards;
        };
        let local = &store.attached_devices;
        let label = computers::this_machine_label();
        for item in local
            .list(&scope)
            .filter(|item| item.adapter != Adapter::AppleMirroring)
        {
            cards.push(AttachedCard::saved("local", label, item));
        }
        if let Some(directory) = computers::current(cx) {
            // A Cloud entry is never an instruction to capture the local mirror.
            for host in directory.others() {
                for item in host.attachments.iter().flatten() {
                    cards.push(AttachedCard::saved(
                        &host.id,
                        &directory.device_label(host),
                        item,
                    ));
                }
            }
            if let Some(host) = directory.this_registration() {
                for item in host.attachments.iter().flatten() {
                    if item.adapter != Adapter::AppleMirroring
                        && local.resolve(&scope, item.id).is_none()
                    {
                        cards.push(AttachedCard::saved("local", label, item));
                    }
                }
            }
        }
        cards
    }
}
