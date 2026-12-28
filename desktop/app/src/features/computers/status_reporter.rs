//! Bind the Application's local Agent status reporter to the window lifetime.
//! Device grants, IPC snapshots, election and Cloud heartbeat stay in Client.
use super::agent_scope::SharedAgentScope;
use crate::features::cloud::account::{account, broker_and_binding};
use gpui::{App, AppContext, Context, Entity, Global};
pub use po_client::application::computers::session_status::LocalRemoteSessionInfo;
use po_client::{
    application::computers::session_status::StatusReporter,
    server_access::local::LocalServerStatuses,
};
use std::sync::Arc;

/// Observable GPUI entity notifying Machine A's sidebar whenever another
/// computer initiates or updates a local session on this machine.
pub struct LocalRemoteSessions {
    sessions: Vec<LocalRemoteSessionInfo>,
}

impl LocalRemoteSessions {
    pub fn sessions(&self) -> &[LocalRemoteSessionInfo] {
        &self.sessions
    }

    fn replace(&mut self, next: Vec<LocalRemoteSessionInfo>, cx: &mut Context<Self>) {
        if self.sessions != next {
            self.sessions = next;
            cx.notify();
        }
    }
}

struct LocalRemoteSessionsGlobal(Entity<LocalRemoteSessions>);
impl Global for LocalRemoteSessionsGlobal {}

pub fn local_remote_sessions(cx: &mut App) -> Entity<LocalRemoteSessions> {
    if let Some(existing) = cx.try_global::<LocalRemoteSessionsGlobal>() {
        return existing.0.clone();
    }
    let entity = cx.new(|_| LocalRemoteSessions {
        sessions: Vec::new(),
    });
    cx.set_global(LocalRemoteSessionsGlobal(entity.clone()));
    entity
}

struct ReporterGlobal {
    reporter: StatusReporter,
    _account_sub: Option<gpui::Subscription>,
}

impl Global for ReporterGlobal {}

pub fn start_status_reporter(
    cx: &mut App,
    source: Arc<LocalServerStatuses>,
    scope: SharedAgentScope,
) {
    if !po_client::server_access::AVAILABLE
        || cfg!(test)
        || cx.try_global::<ReporterGlobal>().is_some()
    {
        return;
    }
    let (reporter, mut updates) = StatusReporter::start(source, &scope, broker_and_binding(cx));
    let list = local_remote_sessions(cx);
    cx.spawn(async move |cx| {
        while updates.changed().await.is_ok() {
            let sessions = updates.borrow_and_update().current();
            list.update(cx, |list, cx| list.replace(sessions, cx));
        }
    })
    .detach();

    cx.on_app_quit(|cx| cx.global::<ReporterGlobal>().reporter.shutdown())
        .detach();
    let sub =
        account(cx).map(|entity| cx.observe(&entity, |_, cx| sync_status_reporter_account(cx)));
    cx.set_global(ReporterGlobal {
        reporter,
        _account_sub: sub,
    });
}

pub fn sync_status_reporter_account(cx: &App) {
    if let Some(service) = cx.try_global::<ReporterGlobal>() {
        service.reporter.sync_account(broker_and_binding(cx));
    }
}

pub fn request_status_snapshot(cx: &App) {
    if let Some(service) = cx.try_global::<ReporterGlobal>() {
        service.reporter.request_snapshot();
    }
}
