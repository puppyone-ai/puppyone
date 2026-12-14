//! Codex's local setup route: official guide and a reviewed install recipe.
//! Registered by the composition root into `platform::local_agent_setup`.
use crate::platform::local_agent_setup::{ALL_PLATFORMS, Algorithm, Recipe, Route, Strategy};

/// `codexActivationRecipe`: official npm platform artifacts, integrity
/// reviewed 2026-09-20.
fn recipe(platform: &str, arch: &str) -> Option<Recipe> {
    let digest = match (platform, arch) {
        ("darwin", "arm64") => {
            "cYxzGcRRoBrncyHlR8ed4yXwcoVJZC1pipGULSyJkGFKXJw/Uu57BklvzayuAptjJIipamnOk32CfUkk1F0bLw=="
        }
        ("darwin", "x64") => {
            "FDpc+PdELYlyDnhd76Ckm6jNLF+1n3x34Ygd4QLQger810Vkxx/InQ5LY5jwkecJYKcbvyhMmuxTspaj1dLZrA=="
        }
        _ => return None,
    };
    let triple = if arch == "arm64" { "aarch64" } else { "x86_64" };
    Some(Recipe {
        setup_id: "codex",
        version: "0.155.1",
        entry: "codex",
        binary: format!("vendor/{triple}-apple-darwin/bin/codex"),
        url: format!("https://registry.npmjs.org/@openai/codex/-/codex-0.155.1-darwin-{arch}.tgz"),
        algorithm: Algorithm::Sha512,
        digest,
    })
}

pub const ROUTE: Route = Route {
    id: super::spec::CANONICAL_ID,
    display_name: super::spec::DISPLAY_NAME,
    publisher: "OpenAI",
    guide_url: "https://developers.openai.com/codex/cli",
    platforms: ALL_PLATFORMS,
    strategy: Strategy::ExternalCli,
    chat: true,
    terminal: true,
    terminal_sort_order: 1,
    companion: Some("com.openai.codex"),
    recipe,
    chat_note_key: None,
};
