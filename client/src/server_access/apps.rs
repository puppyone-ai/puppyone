//! No connection pooling, command fallback, automatic retry or credential export.
use super::{ServerError, connections::ServerConnections};
use crate::application::computers::Device;
use po_contracts::apps::{MAX_REPLY, Reply, Request, Response};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub struct AppsClient<'a>(pub(crate) &'a ServerConnections);

impl AppsClient<'_> {
    pub(crate) async fn request(
        &self,
        device: &Device,
        request: &Request,
    ) -> Result<Response, ServerError> {
        if !request.valid() {
            return Err(ServerError::new("invalid_request"));
        }
        let payload =
            serde_json::to_vec(request).map_err(|_| ServerError::new("invalid_request"))?;
        let access = self.0.connect_apps(device).await?;
        let channel = tokio::time::timeout(Duration::from_secs(20), access.apps_channel())
            .await
            .map_err(|_| ServerError::new("device_timeout"))??;
        let mut stream = channel.into_stream();
        self.0.check_login()?;
        let lost = || ServerError::lost(request.action.writes());
        let reply = tokio::time::timeout(Duration::from_secs(60), async {
            stream
                .write_u32(payload.len() as u32)
                .await
                .map_err(|_| lost())?;
            stream.write_all(&payload).await.map_err(|_| lost())?;
            let n = stream.read_u32().await.map_err(|_| lost())? as usize;
            if n > MAX_REPLY {
                return Err(lost());
            }
            let mut data = vec![0; n];
            stream.read_exact(&mut data).await.map_err(|_| lost())?;
            serde_json::from_slice::<Reply>(&data)
                .map_err(|_| lost())?
                .map_err(|e| ServerError::new(e.code()))
        })
        .await
        .map_err(|_| lost())?;
        self.0.check_login().map_err(|_| lost())?;
        reply
    }
}
