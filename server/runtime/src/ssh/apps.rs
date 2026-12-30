//! One bounded typed request per restricted connection, no PTY or shell.
use super::*;
use po_contracts::apps::{Error, MAX_REPLY, MAX_REQUEST, Reply, Request};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
    ) -> Result<(), russh::Error> {
        let Some(expires) = self.authority.as_ref().and_then(Authority::apps_expiry) else {
            return session.channel_failure(id);
        };
        let (Some(handler), Some(channel)) = (self.server.apps.clone(), self.channels.remove(&id))
        else {
            return session.channel_failure(id);
        };
        self.authority = None;
        let caller = self.folder.clone();
        session.channel_success(id)?;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let read = async {
                let n = stream.read_u32().await.ok()? as usize;
                if n > MAX_REQUEST {
                    return None;
                }
                let mut data = vec![0; n];
                stream.read_exact(&mut data).await.ok()?;
                serde_json::from_slice::<Request>(&data)
                    .ok()
                    .filter(Request::valid)
            };
            let reply: Reply = match tokio::time::timeout(Duration::from_secs(10), read).await {
                Ok(Some(req)) => {
                    let Ok(result) = tokio::task::spawn_blocking(move || {
                        if Self::now() >= expires {
                            return Err(Error::PermissionDenied);
                        }
                        handler.handle(&caller, req)
                    })
                    .await
                    else {
                        return;
                    };
                    result
                }
                _ => Err(Error::InvalidRequest),
            };
            if let Ok(data) = serde_json::to_vec(&reply)
                && data.len() <= MAX_REPLY
                && stream.write_u32(data.len() as u32).await.is_ok()
            {
                let _ = stream.write_all(&data).await;
                let _ = stream.shutdown().await;
            }
        });
        Ok(())
    }
}
