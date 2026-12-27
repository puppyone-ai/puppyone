//! Access to the Cloud relay as one authenticated account.
use super::{
    account::{Broker, Cancellation, model::Binding},
    authorization::{auth_failure, caller_failure},
};
mod screen;
pub(crate) use screen::personal_screen;
use po_contracts::server::ServerError;
use po_transport::relay::CertificateScope;
pub use po_transport::relay::{AccessGateway, Socket};
use serde_json::Value;
use std::sync::Arc;

/// The access side through the account's broker.
pub struct CloudGateway {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub cancel: Cancellation,
}
impl AccessGateway for CloudGateway {
    fn catalog(&self) -> Result<Value, ServerError> {
        self.registered_devices()
    }
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError> {
        self.issue(device, public_key, None)
    }
    fn device_certificate(
        &self,
        device: &str,
        grant: &str,
        key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(
            device,
            key,
            Some((grant, CertificateScope::ExecuteOnComputer)),
        )
    }

    fn exec_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(
            device,
            public_key,
            Some((folder, CertificateScope::ExecuteInFolder)),
        )
    }

    fn read_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(device, public_key, Some((folder, CertificateScope::Read)))
    }

    fn revoke(&self, device: &str) -> Result<Value, ServerError> {
        let result = self.access(device, "revoke")?;
        if result["revoked"].as_bool().is_none() {
            return Err(ServerError::new("invalid_response"));
        }
        Ok(result)
    }
    fn origin(&self) -> url::Url {
        let api = url::Url::parse(self.binding.environment.api()).expect("validated API");
        url::Url::parse(&api.origin().ascii_serialization()).expect("origin")
    }
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, ServerError> {
        let device_scope;
        let folder = if let Some(id) = url
            .path()
            .strip_prefix("/api/v1/hosts/devices/")
            .and_then(|p| p.strip_suffix("/tunnel"))
        {
            device_scope = format!("device-exec-v1:{id}");
            &device_scope
        } else {
            url.path()
                .strip_prefix("/api/v1/hosts/folders/")
                .and_then(|rest| rest.strip_suffix("/tunnel"))
                .unwrap_or("")
        };
        let headers = crate::cloud_access::devices::status::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "tunnel",
            folder,
            &self.cancel,
        )
        .map_err(caller_failure)?;
        let result =
            self.broker
                .server_tunnel_with_headers(&self.binding, url, &headers, &self.cancel);
        if let Err(ref err) = result {
            crate::cloud_access::devices::status::note_signed_refusal(
                &self.broker,
                &self.binding,
                &headers,
                err,
            );
        }
        result
            .map(|socket| Box::new(socket) as Box<dyn Socket>)
            .map_err(|e| auth_failure(&e))
    }
}
