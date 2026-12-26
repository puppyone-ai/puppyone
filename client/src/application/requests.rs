//! Plan a named operation without giving views control over methods, credentials,
//! origins or protocols. Cloud and Server each verify the actual caller.
use po_contracts::cloud::ApiRequest;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Cloud,
    Server,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Api,
    Shared,
    Bytes,
    Bff,
    Proof,
    Socket,
    Relay,
    Sdk,
    Public,
    Local,
    Login,
}

#[derive(Deserialize)]
struct Spec(String, String, #[serde(default)] Transport);

struct Catalog {
    cloud: BTreeMap<String, Spec>,
    server: BTreeMap<String, Spec>,
}

fn catalog() -> &'static Catalog {
    static OPERATIONS: OnceLock<Catalog> = OnceLock::new();
    OPERATIONS.get_or_init(|| Catalog {
        cloud: serde_json::from_str(crate::cloud_access::OPERATIONS).expect("Cloud operations"),
        server: serde_json::from_str(crate::server_access::OPERATIONS).expect("Server operations"),
    })
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Plan {
    pub access: Access,
    pub transport: Transport,
    pub method: &'static str,
    pub endpoint: String,
    pub retry: bool,
}

// Encode a raw parameter once, matching encodeURIComponent. For a file path
// each segment is escaped separately and no segment can traverse upwards.
fn parameter(input: &str, path: bool) -> Result<String, &'static str> {
    if input.trim().is_empty()
        || input.chars().any(char::is_control)
        || input.contains('\\')
        || input
            .split('/')
            .any(|part| matches!(part, "." | "..") || (path && part.is_empty()))
    {
        return Err("invalid_target");
    }
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) || path && byte == b'/' {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(out, "%{byte:02X}").unwrap();
        }
    }
    Ok(out)
}

fn address(template: &str, args: &[String], query: &str) -> Result<String, &'static str> {
    let mut rest = template;
    let mut out = String::with_capacity(template.len() + query.len());
    for value in args {
        let (base, tail) = rest.split_once('{').ok_or("invalid_arguments")?;
        let (slot, suffix) = tail.split_once('}').ok_or("invalid_operation")?;
        out.push_str(base);
        out.push_str(&parameter(value, slot.starts_with('*'))?);
        rest = suffix;
    }
    if rest.contains('{') {
        return Err("invalid_arguments");
    }
    out.push_str(rest);
    let query = query.strip_prefix('?').unwrap_or(query);
    if !query.is_empty() {
        // Proxy resource paths and proof destinations are fixed in the spec.
        if query.contains('#')
            || query.chars().any(char::is_control)
            || (out.contains('?')
                && url::form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == "path"))
        {
            return Err("invalid_query");
        }
        out.push(if out.contains('?') { '&' } else { '?' });
        out.push_str(query);
    }
    Ok(out)
}

/// The two tables are disjoint. A request to a project proxy may still
/// target an Agent, a file session or a screen on a PuppyOne Server.
pub fn plan(operation: &str, arguments: &[String], query: &str) -> Result<Plan, &'static str> {
    let registry = catalog();
    let (access, spec) = match (
        registry.cloud.get(operation),
        registry.server.get(operation),
    ) {
        (Some(op), None) => (Access::Cloud, op),
        (None, Some(op)) => (Access::Server, op),
        _ => return Err("unknown_operation"),
    };
    let Spec(method, template, transport) = spec;
    if !query.is_empty()
        && matches!(
            transport,
            Transport::Relay
                | Transport::Socket
                | Transport::Sdk
                | Transport::Proof
                | Transport::Local
                | Transport::Login
        )
    {
        return Err("invalid_query");
    }
    let endpoint = address(template, arguments, query)?;
    let retry = if matches!(
        transport,
        Transport::Api | Transport::Shared | Transport::Bytes
    ) {
        let path = endpoint.split('?').next().ok_or("invalid_operation")?;
        let request = ApiRequest {
            method: method.parse().map_err(|_| "invalid_operation")?,
            path: path
                .strip_prefix("/api/v1")
                .ok_or("invalid_operation")?
                .to_owned(),
            query: vec![],
            body: None,
            idempotency_key: None,
        };
        request.safe_session_retry()
    } else {
        false
    };
    Ok(Plan {
        access,
        transport: *transport,
        method,
        endpoint,
        retry,
    })
}

#[cfg(test)]
#[path = "../../../tests/regression/workspace/unit/po_client/application/requests.rs"]
mod unit_tests;
