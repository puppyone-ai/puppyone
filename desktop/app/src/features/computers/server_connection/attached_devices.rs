//! One publisher per local Server connection, independent of the window count.
//! A directory refresh retries unsent changes. Never start a Server or borrow
//! another login just to list or publish an attachment.
use super::{LocalCommand, LocalServerConnection, registration};
use crate::features::{computers, settings::PreferencesStore};
use gpui::{App, Context, Entity};
use po_client::application::computers::commands::account_key;
use po_contracts::attached_devices::AttachmentId;
use std::{collections::HashMap, time::Instant};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct SyncState {
    busy: bool,
    retry_after: HashMap<AttachmentId, Instant>,
    restored: Option<(String, Uuid)>,
}

impl LocalServerConnection {
    pub(crate) fn watch_attached_devices(store: &Entity<PreferencesStore>, cx: &mut App) {
        let directory = computers::global(cx);
        let link = computers::local_server(cx);
        link.update(cx, |this, cx| {
            cx.observe(store, |s, store, cx| s.publish_next(&store, cx))
                .detach();
            let prefs = store.clone();
            cx.observe(&directory, move |s, _, cx| s.publish_next(&prefs, cx))
                .detach();
            this.publish_next(store, cx);
        });
    }

    fn publish_next(&mut self, store: &Entity<PreferencesStore>, cx: &mut Context<Self>) {
        if self.attachment_sync.busy
            || !store.read(cx).drained()
            || self.peer.as_ref().is_none_or(|peer| peer.is_closed())
        {
            return;
        }
        let Some(binding) = self.authorized_session(cx) else {
            return;
        };
        let Some(directory) = computers::current(cx).filter(|d| !d.is_fixture()) else {
            return;
        };
        let Some(device) = directory
            .this_registration()
            .filter(|d| d.state == "active")
        else {
            return;
        };
        let Some(remote) = device.attachments.as_deref() else {
            return;
        };
        let Ok(host) = Uuid::parse_str(device.registration()) else {
            return;
        };
        if self.local_machine(Some(&binding)).current.as_deref() != Some(device.registration()) {
            return;
        }
        let scope = account_key(binding.environment.api(), &binding.user);
        let key = (scope.clone(), host);
        // A cached snapshot that predates a successful remove cannot restore
        // the entry. Only recover the system slot once per enrollment.
        let recover = self.attachment_sync.restored.as_ref() != Some(&key);
        let snapshot = if recover { remote } else { &[] };
        self.attachment_sync.restored = Some(key);
        let mut book = store.read(cx).state.attached_devices.clone();
        book.reconcile(&scope, host, snapshot);
        if book != store.read(cx).state.attached_devices {
            store.update(cx, |s, cx| s.change(|p| p.attached_devices = book, cx));
            return; // Wait for the pinned IDs to reach disk before publishing.
        }
        let now = Instant::now();
        self.attachment_sync.retry_after.retain(|_, due| *due > now);
        let Some(change) = book.pending(&scope, host).into_iter().find(|change| {
            !self
                .attachment_sync
                .retry_after
                .contains_key(&change.attachment.id)
        }) else {
            return;
        };
        let command = LocalCommand::ChangeAttachment {
            session: registration(&binding, &self.name),
            change: change.clone(),
        };
        let prefs = store.clone();
        self.attachment_sync.busy = true;
        self.call(command, cx, move |s, result, cx| {
            s.attachment_sync.busy = false;
            if s.authorized_session(cx).as_ref() != Some(&binding) {
                return;
            }
            let ack = result
                .ok()
                .filter(|reply| reply["id"] == serde_json::json!(change.attachment.id))
                .and_then(|reply| reply["removed"].as_bool());
            let Some(removed) = ack else {
                // A rejected or unavailable adapter cannot starve the other devices.
                s.attachment_sync
                    .retry_after
                    .insert(change.attachment.id, Instant::now() + computers::REFRESH);
                s.publish_next(&prefs, cx);
                return;
            };
            prefs.update(cx, |store, cx| {
                store.change(
                    |p| {
                        p.attached_devices.acknowledge(&scope, &change, removed);
                    },
                    cx,
                )
            });
            cx.defer(|cx| computers::refresh_computers(true, cx));
        });
    }
}
