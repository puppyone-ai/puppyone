//! The desktop scene only receives display data. The native side owns all
//! credentials, executable paths and invocation details.
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Config {
    pub replay: bool,
    pub reduced: bool,
    pub chinese: bool,
    pub mac: bool,
    pub inset: f32,
}

#[derive(Serialize)]
pub(super) struct Agent {
    pub id: &'static str,
    pub state: &'static str,
    pub error: Option<&'static str>,
    pub guided: bool,
}

#[derive(Serialize)]
pub(super) struct Workspace {
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    pub signed: bool,
    pub peer: Option<String>,
    pub agents: Vec<Agent>,
    pub scanning: bool,
    pub scan_failed: bool,
    pub signing: bool,
    pub reopen: bool,
    pub auth_error: Option<&'static str>,
    pub workspace: Option<Workspace>,
}

#[derive(Serialize)]
pub(super) struct Reply<'a> {
    pub event: &'a str,
    pub message: Option<&'a str>,
}

pub(super) fn encode(data: &impl Serialize) -> String {
    serde_json::to_string(data).expect("onboarding message must serialize")
}
