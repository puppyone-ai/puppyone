//! Cursor's local setup route: official guide and a reviewed install recipe.
//! Registered by the composition root into `platform::local_agent_setup`.
use crate::platform::local_agent_setup::{Algorithm, Recipe, Route, Strategy};

/// `cursorActivationRecipe`: the official cursor.com/install archives,
/// downloaded and hashed 2026-09-20 (the product's hex digests, as base64).
fn recipe(platform: &str, arch: &str) -> Option<Recipe> {
    let digest = match (platform, arch) {
        ("darwin", "arm64") => "Tme5rIDMSlbgqRs7Q3iU4LpInvfsN/Eg2AhNK/0CCV0=",
        ("darwin", "x64") => "9CmK9xFKV84xfdwTpJwnPhETsCfj5regdpuO81ZeaJc=",
        _ => return None,
    };
    Some(Recipe {
        setup_id: "cursor",
        version: "2026.09.18-9a7762b",
        entry: "cursor-agent",
        binary: "cursor-agent".into(),
        url: format!(
            "https://downloads.cursor.com/lab/2026.09.18-9a7762b/darwin/{arch}/agent-cli-package.tar.gz"
        ),
        algorithm: Algorithm::Sha256,
        digest,
    })
}

pub const ROUTE: Route = Route {
    id: super::spec::CANONICAL_ID,
    display_name: "Cursor Agent",
    publisher: super::spec::DISPLAY_NAME,
    guide_url: "https://cursor.com/docs/cli/installation",
    platforms: &["darwin", "linux"],
    strategy: Strategy::ExternalCli,
    chat: true,
    terminal: true,
    terminal_sort_order: 3,
    companion: Some("com.todesktop.230313mzl4w4u92"),
    recipe,
    chat_note_key: None,
};
