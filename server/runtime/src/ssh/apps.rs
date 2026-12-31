//! One Apps exchange per restricted connection. Only the authorized App may own a PTY.
use super::*;
impl ServerSsh {
    pub(crate) fn apps_endpoint(&self) -> Option<Self> {
        self.apps.as_ref()?;
        self.restricted_keys.as_ref()?;
        let mut server = self.clone();
        server.apps_endpoint = true;
        server.execution = None;
        server.device_execution = None;
        server.files = None;
        server.git = None;
        server.agent_sessions = None;
        server.agent_bridge_dir = None;
        Some(server)
    }
}

impl Connection {
    pub(super) fn apps(
        &mut self,
        id: ChannelId,
        session: &mut Session,
        subsystem: &str,
    ) -> Result<(), russh::Error> {
        let Some(expires) = self.authority.as_ref().and_then(Authority::apps_expiry) else {
            return session.channel_failure(id);
        };
        let (Some(handler), Some(channel)) = (self.server.apps.clone(), self.channels.remove(&id))
        else {
            return session.channel_failure(id);
        };
        self.authority = None;
        let caller = if subsystem == po_contracts::apps::CHAT {
            format!("chat/{}", self.folder)
        } else {
            self.folder.clone()
        };
        let legacy = subsystem == po_contracts::apps::SUBSYSTEM;
        session.channel_success(id)?;
        tokio::spawn(crate::app_session::serve(
            channel.into_stream(),
            handler,
            caller,
            expires,
            legacy,
        ));
        Ok(())
    }
}
