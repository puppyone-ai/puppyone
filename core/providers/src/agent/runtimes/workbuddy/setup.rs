//! WorkBuddy's local setup route: official guide.
//! Registered by the composition root into `platform::local_agent_setup`.
use crate::platform::local_agent_setup::{Route, Strategy, guided};

pub const CHINA_ROUTE: Route = Route {
    id: "workbuddy-china",
    display_name: "WorkBuddy (China)",
    publisher: "WorkBuddy (China)",
    guide_url: "https://www.codebuddy.cn/docs/workbuddy/FirstTask",
    platforms: &["darwin", "win32"],
    strategy: Strategy::AppBundledRuntime,
    chat: true,
    terminal: false,
    terminal_sort_order: 100,
    companion: None,
    recipe: guided,
    chat_note_key: None,
};

pub const INTERNATIONAL_ROUTE: Route = Route {
    id: "workbuddy-international",
    display_name: "WorkBuddy (International)",
    publisher: "WorkBuddy (International)",
    guide_url: "https://www.codebuddy.ai/docs/workbuddy",
    platforms: &["darwin", "win32"],
    strategy: Strategy::AppBundledRuntime,
    chat: true,
    terminal: false,
    terminal_sort_order: 100,
    companion: None,
    recipe: guided,
    chat_note_key: None,
};
