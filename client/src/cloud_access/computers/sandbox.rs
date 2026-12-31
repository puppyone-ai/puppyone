//! Cloud Computer sandbox features, settings, and screen session admission
//! (`cloudSandboxFeatures.ts`, `cloudScreenState.ts`, `CloudComputerScreen.tsx`,
//! `CloudComputerSettings.tsx`).
use crate::application::screen::CloudScreenPlan;
use crate::cloud_access::model;
use crate::{
    cloud_access::account as auth,
    cloud_access::account::{
        Broker, Cancellation,
        model::{ApiRequest, Binding},
    },
};
use po_transport::screen::{ConnectedScreen, IceServerSpec};
use reqwest::Method;
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex};

pub const SCREEN_STREAM_FEATURE: &str = "screen_stream";
pub const VNC_TRANSPORT: &str = "vnc";
pub const WEBRTC_TRANSPORT: &str = "webrtc";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxSlot {
    SidebarFooter,
    EditorSurface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxError {
    PlanRequired,
    HoursExhausted,
    Busy,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenConnectError {
    Asleep,
    PlanRequired,
    HoursExhausted,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SandboxSettings {
    pub desktop: Option<bool>,
    pub screen_stream: Option<bool>,
    pub isolated_agent_sandboxes: Option<bool>,
    pub apply_now: Option<bool>,
    /// The operating system, fixed once the computer first starts.
    pub platform: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxFeature {
    pub id: String,
    pub installed: bool,
    pub enabled: bool,
    pub preview: bool,
    pub reason: Option<String>,
    pub transport: Option<String>,
    pub requires: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudSandbox {
    pub profile: Option<String>,
    pub next_profile: Option<String>,
    pub settings: SandboxSettings,
    pub features: Vec<SandboxFeature>,
    pub desktop_entitled: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenAvailability {
    Stream { transport: String },
    Preview,
    PlanRequired,
    Install { pending: bool },
    StreamOff,
    Unavailable,
}

impl CloudSandbox {
    /// `cloudScreenFeature`: the resolved `screen_stream` feature, if reported.
    pub fn screen_feature(&self) -> Option<&SandboxFeature> {
        self.features.iter().find(|f| f.id == SCREEN_STREAM_FEATURE)
    }

    fn plan_gated(&self) -> bool {
        self.desktop_entitled == Some(false)
            || self.features.iter().any(|f| {
                (f.id == "desktop" || f.id == SCREEN_STREAM_FEATURE)
                    && f.reason.as_deref() == Some("not_entitled")
            })
    }

    /// The bound computer has an entitled screen ready to show/stream: its
    /// Profile ships `screen_stream` (or preview) and the user is entitled to
    /// use it. A stream the owner turned off is still present.
    pub fn screen_present(&self) -> bool {
        !self.plan_gated()
            && self
                .screen_feature()
                .is_some_and(|f| f.installed || f.preview)
    }

    /// `cloudSandboxContributions`: enabled client entry points for `slot`.
    pub fn contributions(&self, slot: Option<SandboxSlot>) -> Vec<&'static str> {
        let _ = slot;
        if !self.plan_gated()
            && self
                .features
                .iter()
                .any(|f| f.id == SCREEN_STREAM_FEATURE && f.enabled)
        {
            vec![SCREEN_STREAM_FEATURE]
        } else {
            Vec::new()
        }
    }

    /// Whether a Cloud Computer can issue a screen ticket. Each ticket selects its own transport.
    pub fn availability(&self) -> ScreenAvailability {
        let feature = self.screen_feature();
        if let Some(f) = feature
            && f.preview
        {
            return ScreenAvailability::Preview;
        }
        if self.plan_gated() {
            return ScreenAvailability::PlanRequired;
        }
        if feature.is_none()
            || feature.is_some_and(|f| {
                f.reason.as_deref() == Some("not_installed")
                    || (f.reason.as_deref() == Some("requires") && !f.installed)
            })
        {
            return ScreenAvailability::Install {
                pending: self.next_profile.as_deref() == Some("desktop"),
            };
        }
        let f = feature.expect("checked Some above");
        if f.reason.as_deref() == Some("user_disabled") {
            return ScreenAvailability::StreamOff;
        }
        match f.transport.as_deref() {
            Some(transport @ (VNC_TRANSPORT | WEBRTC_TRANSPORT)) if f.enabled => {
                ScreenAvailability::Stream {
                    transport: transport.to_owned(),
                }
            }
            _ => ScreenAvailability::Unavailable,
        }
    }

    pub fn desktop_enabled(&self) -> bool {
        self.screen_feature().is_some_and(|f| f.installed)
            || self
                .settings
                .desktop
                .unwrap_or_else(|| self.next_profile.as_deref() == Some("desktop"))
    }

    pub fn stream_enabled(&self) -> bool {
        self.settings.screen_stream.unwrap_or(true)
    }

    pub fn isolated_agent_sandboxes_enabled(&self) -> bool {
        self.settings.isolated_agent_sandboxes.unwrap_or(false)
    }

    pub fn desktop_pending(&self) -> bool {
        match (self.profile.as_deref(), self.next_profile.as_deref()) {
            (Some(profile), Some(next)) if !profile.is_empty() && !next.is_empty() => {
                profile != next
            }
            _ => false,
        }
    }
}

/// `readCloudSandbox`: tolerates older servers without Profiles and malformed rows.
pub fn read_sandbox(value: &Value) -> CloudSandbox {
    let Some(obj) = value.as_object() else {
        return CloudSandbox::default();
    };
    let settings = obj
        .get("settings")
        .and_then(Value::as_object)
        .map(|s| SandboxSettings {
            desktop: s.get("desktop").and_then(Value::as_bool),
            screen_stream: s.get("screen_stream").and_then(Value::as_bool),
            isolated_agent_sandboxes: s.get("isolated_agent_sandboxes").and_then(Value::as_bool),
            apply_now: None,
            platform: None,
        })
        .unwrap_or_default();
    let features = obj
        .get("features")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(read_feature).collect())
        .unwrap_or_default();
    CloudSandbox {
        profile: obj
            .get("profile")
            .and_then(Value::as_str)
            .map(str::to_owned),
        next_profile: obj
            .get("next_profile")
            .and_then(Value::as_str)
            .map(str::to_owned),
        settings,
        features,
        desktop_entitled: obj.get("desktop_entitled").and_then(Value::as_bool),
    }
}

fn read_feature(value: &Value) -> Option<SandboxFeature> {
    let obj = value.as_object()?;
    let id = obj.get("id")?.as_str()?.to_owned();
    let enabled = obj.get("enabled")?.as_bool()?;
    let requires = obj
        .get("requires")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(SandboxFeature {
        id,
        installed: obj
            .get("installed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        enabled,
        preview: obj.get("preview").and_then(Value::as_bool).unwrap_or(false),
        reason: obj.get("reason").and_then(Value::as_str).map(str::to_owned),
        transport: obj
            .get("transport")
            .and_then(Value::as_str)
            .map(str::to_owned),
        requires,
    })
}

fn unwrap_envelope(mut value: Value) -> Value {
    if value.get("code") == Some(&Value::from(0)) && value.get("data").is_some() {
        value["data"].take()
    } else {
        value
    }
}

/// Reads `workspace.sandbox` from `GET /projects/{project_id}/workbench`.
pub(crate) fn fetch_project_sandbox(
    broker: &Broker,
    binding: &Binding,
    project_id: &str,
    cancel: &Cancellation,
) -> std::result::Result<CloudSandbox, SandboxError> {
    if !model::identifier(project_id) {
        return Err(SandboxError::Failed);
    }
    let req = ApiRequest {
        idempotency_key: None,
        method: Method::GET,
        path: format!("/projects/{project_id}/workbench"),
        query: Vec::new(),
        body: None,
    };
    let response = broker
        .request_scoped(binding, &req, cancel)
        .map_err(|_| SandboxError::Failed)?;
    let unwrapped = unwrap_envelope(response);
    Ok(read_sandbox(&unwrapped["workspace"]["sandbox"]))
}

/// The body of `PUT /workbench/sandbox`: only the settings given; `None`
/// when there is nothing to change.
pub fn settings_body(patch: &SandboxSettings) -> Option<Value> {
    let mut body = Map::new();
    if let Some(desktop) = patch.desktop {
        body.insert("desktop".into(), Value::Bool(desktop));
    }
    if let Some(stream) = patch.screen_stream {
        body.insert("screen_stream".into(), Value::Bool(stream));
    }
    if let Some(isolated) = patch.isolated_agent_sandboxes {
        body.insert("isolated_agent_sandboxes".into(), Value::Bool(isolated));
    }
    if let Some(platform) = patch.platform {
        body.insert("platform".into(), platform.into());
    }
    if patch.apply_now == Some(true) {
        body.insert("apply_now".into(), Value::Bool(true));
    }
    (!body.is_empty()).then_some(Value::Object(body))
}

fn map_sandbox_error(error: auth::Error) -> SandboxError {
    match error {
        auth::Error::Response(
            402 | 503,
            Some("workbench_hours_exhausted" | "runtime_credit_insufficient"),
            _,
        ) => SandboxError::HoursExhausted,
        auth::Error::Http(402)
        | auth::Error::Service(402, _)
        | auth::Error::Response(402, _, _) => SandboxError::PlanRequired,
        auth::Error::Http(409)
        | auth::Error::Service(409, _)
        | auth::Error::Response(409, _, _) => SandboxError::Busy,
        _ => SandboxError::Failed,
    }
}

/// Sends `PUT /projects/{project_id}/workbench/sandbox` and parses the updated sandbox.
pub(crate) fn update_project_sandbox(
    broker: &Broker,
    binding: &Binding,
    project_id: &str,
    patch: SandboxSettings,
    cancel: &Cancellation,
) -> std::result::Result<CloudSandbox, SandboxError> {
    if !model::identifier(project_id) {
        return Err(SandboxError::Failed);
    }
    let body = settings_body(&patch).ok_or(SandboxError::Failed)?;
    let req = ApiRequest {
        idempotency_key: None,
        method: Method::PUT,
        path: format!("/projects/{project_id}/workbench/sandbox"),
        query: Vec::new(),
        body: Some(body),
    };
    let response = broker
        .request_scoped(binding, &req, cancel)
        .map_err(map_sandbox_error)?;
    Ok(read_sandbox(&unwrap_envelope(response)))
}

fn map_connect_error(error: auth::Error) -> ScreenConnectError {
    if matches!(
        error,
        auth::Error::Service(409, auth::ServiceCode::NotRunning)
            | auth::Error::Response(409, Some("workbench_not_running"), _)
    ) {
        return ScreenConnectError::Asleep;
    }
    match map_sandbox_error(error) {
        SandboxError::HoursExhausted => ScreenConnectError::HoursExhausted,
        SandboxError::PlanRequired => ScreenConnectError::PlanRequired,
        SandboxError::Busy => ScreenConnectError::Failed,
        SandboxError::Failed => ScreenConnectError::Failed,
    }
}

/// Live Cloud workspace handle for sandbox state and screen-stream sessions.
///
/// Like [`crate::cloud_access::chat_metadata::AgentTarget`], this handle binds to the account and
/// project rather than the SSE file-watcher lease so project sandbox updates
/// and `409` sleep detection continue working even after an idle workbench
/// stops its file event stream.
#[derive(Clone)]
pub struct SandboxTarget {
    pub(in crate::cloud_access) broker: Arc<Broker>,
    pub(in crate::cloud_access) binding: Binding,
    pub(in crate::cloud_access) project: String,
    pub(in crate::cloud_access) storage: String,
    pub(in crate::cloud_access) sandbox: Arc<Mutex<CloudSandbox>>,
}

impl SandboxTarget {
    /// Fetches a Cloud Computer's sandbox descriptor without opening or waking
    /// its workspace lease, so Home can inspect and connect its screen in place.
    pub(crate) fn fetch(
        broker: Arc<Broker>,
        binding: Binding,
        project: String,
        cancel: &Cancellation,
    ) -> std::result::Result<Self, SandboxError> {
        let sandbox = fetch_project_sandbox(&broker, &binding, &project, cancel)?;
        Ok(Self {
            broker,
            binding,
            storage: format!("puppyone-cloud://{project}"),
            project,
            sandbox: Arc::new(Mutex::new(sandbox)),
        })
    }

    pub fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sandbox, &other.sandbox)
    }

    pub fn project_id(&self) -> &str {
        &self.project
    }

    pub fn storage(&self) -> &str {
        &self.storage
    }

    pub fn sandbox(&self) -> CloudSandbox {
        self.sandbox.lock().unwrap().clone()
    }

    pub fn set_cached(&self, next: CloudSandbox) {
        *self.sandbox.lock().unwrap() = next;
    }

    pub fn refresh(
        &self,
        cancel: &Cancellation,
    ) -> std::result::Result<CloudSandbox, SandboxError> {
        let next = fetch_project_sandbox(&self.broker, &self.binding, &self.project, cancel)?;
        self.set_cached(next.clone());
        Ok(next)
    }

    pub fn update(
        &self,
        patch: SandboxSettings,
        cancel: &Cancellation,
    ) -> std::result::Result<CloudSandbox, SandboxError> {
        let next =
            update_project_sandbox(&self.broker, &self.binding, &self.project, patch, cancel)?;
        self.set_cached(next.clone());
        Ok(next)
    }

    /// Mint one ticket for each upgrade attempt. A signal failure may consume it.
    /// A sleeping desktop (`409`) keeps the workspace lease intact.
    fn screen_ticket(&self, cancel: &Cancellation) -> Result<Value, ScreenConnectError> {
        cancel.check().map_err(|_| ScreenConnectError::Failed)?;
        self.broker
            .check_binding(&self.binding)
            .map_err(|_| ScreenConnectError::Failed)?;
        let req = ApiRequest {
            idempotency_key: None,
            method: Method::POST,
            path: format!("/projects/{}/workbench/screen/session", self.project),
            query: Vec::new(),
            body: None,
        };
        self.broker
            .request_scoped(&self.binding, &req, cancel)
            .map(unwrap_envelope)
            .map_err(map_connect_error)
    }

    pub(crate) fn connect_screen(
        &self,
        mut prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<(ConnectedScreen, CloudScreenPlan), ScreenConnectError> {
        loop {
            let session = self.screen_ticket(cancel)?;
            let ticket = session["ticket"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(ScreenConnectError::Failed)?;
            let ticket_protocol = format!("puppyone.screen.ticket.{ticket}");
            let ice_servers = parse_ice_servers(&session["ice_servers"]);
            let relay = ice_servers.iter().flat_map(|s| &s.urls).any(|u| {
                u.starts_with("turns:") || (u.starts_with("turn:") && !u.contains("transport=tcp"))
            });
            let plan = CloudScreenPlan::choose(&session, prefer_webrtc && relay)
                .ok_or(ScreenConnectError::Failed)?;
            match plan {
                CloudScreenPlan::WebRtc { allow_rfb } => {
                    let signal = match self.broker.screen_signal(
                        &self.binding,
                        &self.project,
                        ("puppyone.screen.signal.v1", &ticket_protocol),
                        cancel,
                    ) {
                        Ok(socket) => socket,
                        // Only a temporary network failure or an unavailable signaling
                        // endpoint can fall back. Never retry refusals or changed logins.
                        Err(
                            auth::Error::Timeout
                            | auth::Error::Unavailable
                            | auth::Error::Http(404 | 405 | 502 | 504)
                            | auth::Error::Response(404 | 405 | 502 | 504, ..),
                        ) if allow_rfb && !cancel.is_cancelled() => {
                            prefer_webrtc = false;
                            continue;
                        }
                        Err(error) => return Err(map_connect_error(error)),
                    };
                    let region = session["region"].as_str().map(str::to_owned);
                    return Ok((
                        ConnectedScreen::WebRtc {
                            signal,
                            ice_servers,
                            region,
                        },
                        plan,
                    ));
                }
                CloudScreenPlan::Rfb => {
                    let socket = self
                        .broker
                        .screen_stream(
                            &self.binding,
                            &self.project,
                            ("puppyone.screen.v1", &ticket_protocol),
                            cancel,
                        )
                        .map_err(map_connect_error)?;
                    return Ok((ConnectedScreen::Vnc(socket), plan));
                }
            }
        }
    }

    /// Account generation owning this screen, including after a window signs out.
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub(crate) fn login_scope(&self) -> auth::LoginScope {
        auth::LoginScope::pinned(&self.broker, &self.binding)
    }
}

fn parse_ice_servers(value: &Value) -> Vec<IceServerSpec> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let urls: Vec<String> = match obj.get("urls") {
                Some(Value::Array(arr)) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
                Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
                _ => return None,
            };
            if urls.is_empty() {
                return None;
            }
            Some(IceServerSpec {
                urls,
                username: obj
                    .get("username")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                credential: obj
                    .get("credential")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/computers/sandbox.rs"]
mod unit_tests;
