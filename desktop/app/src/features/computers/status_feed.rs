//! GPUI adapter for the client session feed. A window requests a refresh or
//! presents notifications without managing network tasks or device identity.
use gpui::*;
use po_client::{
    application::computers::session_status::{
        DirectoryRefresh, FeedEffect, FeedMessage, RemoteDeviceEntry, RemoteStatusStore,
        SessionFeed, StatusNotification,
    },
    cloud_access::devices::status::RemoteSessionState,
};

pub struct ServerStatusFeed {
    feed: SessionFeed,
}

struct FeedService(Entity<ServerStatusFeed>);
impl Global for FeedService {}

pub fn global(cx: &mut App) -> Entity<ServerStatusFeed> {
    if let Some(service) = cx.try_global::<FeedService>() {
        return service.0.clone();
    }
    let catalog = super::global(cx);
    let entity = cx.new(|cx| {
        cx.observe(&catalog, |this: &mut ServerStatusFeed, catalog, cx| {
            let catalog = catalog.read(cx);
            let owner = catalog.authority.as_ref().filter(|_| !catalog.reauth);
            if this.feed.sync_directory(owner, catalog.registry()) {
                cx.notify();
            }
        })
        .detach();
        let feed = if cfg!(test) {
            SessionFeed::default()
        } else {
            let (feed, inbox) = SessionFeed::subscribe();
            cx.spawn(async move |this, cx| {
                while let Ok(msg) = inbox.recv().await {
                    if this.update(cx, |s, cx| s.handle_message(msg, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            feed
        };
        ServerStatusFeed { feed }
    });
    cx.set_global(FeedService(entity.clone()));
    entity
}

pub fn read(cx: &App) -> Option<&ServerStatusFeed> {
    cx.try_global::<FeedService>().map(|s| s.0.read(cx))
}

impl ServerStatusFeed {
    pub fn store(&self) -> &RemoteStatusStore {
        self.feed.store()
    }

    pub fn device(&self, device_id: &str) -> Option<&RemoteDeviceEntry> {
        self.store().device(device_id)
    }

    pub fn is_device_muted(&self, device_id: &str) -> bool {
        self.store().is_device_muted(device_id)
    }

    pub fn toggle_device_muted(&mut self, device_id: &str, cx: &mut Context<Self>) -> bool {
        let muted = self.feed.store_mut().toggle_device_muted(device_id);
        cx.notify();
        muted
    }

    pub fn set_active_session(&mut self, active: Option<(String, String)>, cx: &mut Context<Self>) {
        self.feed.store_mut().set_active_session(active);
        cx.notify();
    }

    pub fn mark_seen(&mut self, device_id: &str, session_id: &str, cx: &mut Context<Self>) {
        self.feed.store_mut().mark_seen(device_id, session_id);
        cx.notify();
    }

    pub fn ensure(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(catalog) = super::read(cx) else {
            return;
        };
        let login =
            crate::features::cloud::account::broker_and_binding(cx).filter(|(_, binding)| {
                enabled && !catalog.reauth && catalog.authority.as_ref() == Some(binding)
            });
        if self.feed.ensure(login, catalog.registry()) {
            cx.notify();
        }
    }

    pub fn reconcile_now(&mut self) {
        self.feed.reconcile_now();
    }

    /// Records a real session title learned over Channel 1 after the user clicks
    /// into a specific session (never opens tunnels for unopened folders).
    #[allow(dead_code)]
    pub fn record_session_title(
        &mut self,
        device_id: &str,
        session_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .feed
            .store_mut()
            .merge_titles(device_id, &[(session_id.to_owned(), title.to_owned())])
        {
            cx.notify();
        }
    }

    fn handle_message(&mut self, msg: FeedMessage, cx: &mut Context<Self>) {
        let Some(catalog) = super::read(cx) else {
            return;
        };
        match self.feed.apply(msg, catalog.registry()) {
            None => return,
            Some(FeedEffect::SignedOut) => {}
            Some(FeedEffect::Retired(owner)) => {
                super::global(cx).update(cx, |catalog, cx| {
                    if catalog.authority.as_ref() == Some(&owner) && !catalog.reauth {
                        catalog.end_access(cx);
                    }
                });
            }
            Some(FeedEffect::Update {
                notifications,
                directory,
            }) => {
                Self::dispatch_notifications(&notifications);
                if let Some(refresh) = directory {
                    super::global(cx).update(cx, |catalog, cx| {
                        catalog.ensure(true, true, refresh == DirectoryRefresh::Force, cx)
                    });
                }
            }
        }
        cx.notify();
    }

    fn dispatch_notifications(notes: &[StatusNotification]) {
        for note in notes {
            let computer = if note.device_name.trim().is_empty() {
                crate::localization::t("hosts.settings.others").to_owned()
            } else {
                note.device_name.clone()
            };
            let title = match note.state {
                RemoteSessionState::NeedsApproval => crate::localization::tf(
                    "hosts.agent.notify.approvalTitle",
                    &[("computer", computer.into())],
                ),
                RemoteSessionState::NeedsAnswer => crate::localization::tf(
                    "hosts.agent.notify.answerTitle",
                    &[("computer", computer.into())],
                ),
                _ => continue,
            };
            let body = note
                .title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| {
                    crate::localization::t("hosts.agent.notify.bodyFallback").to_owned()
                });
            crate::platform::desktop::send_notification(&title, &body);
        }
    }
}
