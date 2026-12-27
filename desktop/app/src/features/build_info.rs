//! `useDesktopBuildInfo` / `DesktopBuildVersionSettingsRow`: this build's
//! channel and version as Settings › General shows them, and the
//! diagnostics its copy button puts on the clipboard.
use crate::platform::build_identity::{self, Channel};

pub struct BuildInfo {
    /// `CHANNEL_MESSAGE_IDS`.
    pub channel_key: &'static str,
    pub version: String,
}

pub fn current() -> BuildInfo {
    let identity = build_identity::current();
    BuildInfo {
        channel_key: match identity.channel {
            Channel::Dev => "shell.build.channel.dev",
            Channel::Internal => "shell.build.channel.internal",
            Channel::Stable => "shell.build.channel.stable",
        },
        version: identity.version,
    }
}

/// Read the exact feature that the running executable uses. Restoring a
/// binary from a different rollout must fail release verification.
pub(crate) fn executable_identity() -> serde_json::Value {
    let mut identity = build_identity::current().json();
    identity["personalComputersEnabled"] = po_client::server_access::AVAILABLE.into();
    identity
}

/// Collect at copy time. Only the public origin and decisions are useful
/// for diagnosis. Never include account, computer, folder or grant data.
pub(crate) fn diagnostics(cx: &gpui::App) -> String {
    use crate::features::{cloud::account, flags};
    let api = account::environment(cx)
        .and_then(|env| env.api_url("/", &[]).ok())
        .map(|url| url.origin().ascii_serialization());
    let deployment = account::deployment(cx);
    let caps = deployment.capabilities();
    let signed_in = account::has_account(cx);
    let details = serde_json::json!({
        "apiOrigin": api,
        "signedIn": signed_in,
        "automaticConnectionSupported": crate::platform::paths::automatic_server_presence(),
        "personalComputersEnabled": po_client::server_access::AVAILABLE,
        "deploymentSource": deployment.snapshot.map(|d| d.source),
        "stale": deployment.stale,
        "personalComputers": caps.personal_computers,
        "cloudComputers": caps.cloud_computers,
        "screenRelay": caps.screen_relay,
        "cloudScreen": caps.cloud_screen,
        "personalDirectoryAvailable": signed_in && flags::personal_computers_available(cx),
    });
    format!("{}\nComputer discovery {details}", build_identity::current().diagnostics())
}
