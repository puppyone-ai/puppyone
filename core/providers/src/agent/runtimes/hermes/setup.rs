//! Hermes's local setup route: official guide.
//! Registered by the composition root into `platform::local_agent_setup`.
use crate::platform::local_agent_setup::{Route, Strategy, guided};

pub const ROUTE: Route = Route {
    id: super::spec::CANONICAL_ID,
    display_name: "Hermes Agent",
    publisher: "Hermes Agent",
    guide_url: "https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/README.md",
    platforms: &["darwin", "linux"],
    strategy: Strategy::CompanionManagedRuntime,
    chat: true,
    terminal: true,
    terminal_sort_order: 6,
    companion: None,
    recipe: guided,
    chat_note_key: None,
};
