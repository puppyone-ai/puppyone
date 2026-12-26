//! Issue per-connection credentials bound to a device and optional scope.
use super::account::Error as AuthError;
use super::{account::model::ApiRequest, gateway::CloudGateway};
use crate::application::computers::valid_id;
use po_contracts::server::ServerError;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CertificateScope {
    Read,
    ExecuteInFolder,
    ExecuteOnComputer,
}

impl CertificateScope {
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::Read => "read-v1",
            Self::ExecuteInFolder => "exec-v1",
            Self::ExecuteOnComputer => "device-exec-v1",
        }
    }
}

impl CloudGateway {
    pub(super) fn issue(
        &self,
        device: &str,
        public_key: &str,
        folder: Option<(&str, CertificateScope)>,
    ) -> Result<Value, ServerError> {
        if !valid_id(device) || folder.is_some_and(|(f, _)| !valid_id(f)) {
            return Err(ServerError::new("invalid_request"));
        }
        let mut body = json!({ "public_key": public_key });
        let target = match folder {
            Some((id, purpose)) => {
                let field = match purpose {
                    CertificateScope::Read => "read_folder_id",
                    CertificateScope::ExecuteInFolder => "exec_folder_id",
                    CertificateScope::ExecuteOnComputer => "exec_grant",
                };
                body[field] = json!(id);
                format!("{}:{device}:{id}:{public_key}", purpose.prefix())
            }
            None => device.to_owned(),
        };
        let headers = crate::cloud_access::devices::status::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "ssh-certificate",
            &target,
            &self.cancel,
        )
        .map_err(caller_failure)?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: format!("/hosts/devices/{device}/ssh-certificate"),
            query: vec![],
            body: Some(body),
        };
        let result = self.broker.request_scoped_with_headers(
            &self.binding,
            &request,
            &headers,
            &self.cancel,
        );
        if let Err(ref err) = result {
            crate::cloud_access::devices::status::note_signed_refusal(
                &self.broker,
                &self.binding,
                &headers,
                err,
            );
        }
        result.map_err(|e| auth_failure(&e))
    }
}

/// `normalize`: a Cloud refusal keeps its status; anything else is a lost network.
pub fn auth_failure(error: &AuthError) -> ServerError {
    if crate::cloud_access::devices::status::removal_code(error).is_some() {
        // This computer was removed from the account: say so, not "folder unavailable".
        return ServerError {
            code: "computer_removed".into(),
            status: 403,
            outcome_unknown: false,
        };
    }
    let status = match error {
        AuthError::Http(status)
        | AuthError::Service(status, _)
        | AuthError::Response(status, ..) => *status,
        AuthError::InvalidCredentials | AuthError::Expired => 401,
        AuthError::Unavailable
        | AuthError::Timeout
        | AuthError::Cancelled
        | AuthError::SessionChanged => 0,
        _ => 400,
    };
    let code = match status {
        0 => "network_unavailable",
        403 | 404 => "folder_unavailable",
        _ => "file_operation_failed",
    };
    ServerError {
        code: code.into(),
        status,
        outcome_unknown: matches!(error, AuthError::OutcomeUnknown),
    }
}

/// A caller failure happens before the target even gets a chance to authorize a folder.
/// In particular a 403 here is not evidence that the folder was revoked.
pub fn caller_failure(error: AuthError) -> ServerError {
    let mut failure = auth_failure(&error);
    if crate::cloud_access::devices::status::removal_code(&error).is_some() {
        return failure;
    }
    failure.code = match error {
        AuthError::SecureStorage => "caller_identity",
        AuthError::Expired | AuthError::InvalidCredentials | AuthError::SessionChanged => {
            "caller_session"
        }
        _ if failure.status == 401 => "caller_session",
        _ if matches!(failure.status, 404 | 405 | 422) => "caller_protocol",
        _ if matches!(failure.status, 0 | 502..=504) => "caller_network",
        _ => "caller_registration",
    }
    .into();
    // Registration did not write a file. An ambiguous response concerns only the registration.
    failure.outcome_unknown = false;
    failure
}
