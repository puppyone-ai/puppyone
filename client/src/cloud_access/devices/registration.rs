//! Only the routes needed by the local Server can borrow an account.
//! The Server receives the requested result and never a sign-in credential.
use super::{ApiRequest, CloudGateway};
use http::Method;
use serde_json::Value;

impl CloudGateway {
    fn delegate(&self, request: ApiRequest) -> Result<Value, String> {
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(|error| format!("{error:?}"))
    }

    pub(crate) fn model_token(&self) -> Result<Value, String> {
        self.delegate(ApiRequest {
            idempotency_key: None,
            method: Method::POST,
            path: "/ai/model-tokens".into(),
            query: vec![],
            body: None,
        })
    }

    pub(crate) fn registration_request(&self, params: &Value) -> Result<Value, String> {
        const UNAVAILABLE: &str = "This request is not available to the Server.";
        let path = params["route"].as_str().ok_or(UNAVAILABLE)?;
        if !po_transport::control::is_registration_route(path) {
            return Err(UNAVAILABLE.into());
        }
        let method = match params["init"].get("method") {
            None => Method::GET,
            Some(m) => match m.as_str() {
                Some("GET") => Method::GET,
                Some("POST") => Method::POST,
                Some("PATCH") => Method::PATCH,
                Some("DELETE") => Method::DELETE,
                _ => return Err(UNAVAILABLE.into()),
            },
        };
        self.delegate(ApiRequest {
            idempotency_key: None,
            method,
            path: path.to_owned(),
            query: vec![],
            body: params["init"]
                .get("body")
                .filter(|value| !value.is_null())
                .cloned(),
        })
    }
}
