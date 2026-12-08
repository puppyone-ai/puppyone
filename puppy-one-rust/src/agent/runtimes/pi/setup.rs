//! Pi's local setup route: official guide.
//! Registered by the composition root into `platform::local_agent_setup`.
use crate::platform::local_agent_setup::{ALL_PLATFORMS, Route, Strategy, guided};

pub const ROUTE: Route = Route {
    id: super::spec::CANONICAL_ID,
    display_name: "Pi Agent",
    publisher: "Pi Agent",
    guide_url: "https://github.com/earendil-works/pi/tree/main/packages/coding-agent",
    platforms: ALL_PLATFORMS,
    strategy: Strategy::ExternalCli,
    chat: true,
    terminal: true,
    terminal_sort_order: 5,
    companion: None,
    recipe: guided,
    chat_note_key: None,
};
