//! Settings: the preference store and its typed slices, the preference
//! types, and the Settings page. Other features and the window reach it
//! through these exports.
// The preference models, routing preferences, and workspace config live in po-client.
use po_client::application::settings::{
    agent_routing_preferences, preference_types, workspace_config,
};
mod electron_preferences;
mod main;
mod preferences_store;
mod repository_settings;
mod settings_workspace_surface;
mod sidebar;

pub use agent_routing_preferences::{
    AgentRoutePatch, AgentRoutePreference, AgentRoutingPreferences,
};
#[cfg(feature = "dev-capture")]
pub(crate) use main::plan::lab_catalog;
pub(crate) use main::plan::prompt::{BillingIntent, usage_summary};
pub use preference_types::{
    AdeFilesView, ComputersPanel, DeviceWall, ExplorerPins, FilesVisibility, GitSidebarLayout,
    HeaderCoachmarks, HomeSpaceLayout, HomepageLayout, HomepageSort, LeftSidebarCardMark,
    LeftSidebarLayout, PinnedFile, Preferences, RecentProject, RightSidebarSurface,
    SetupSuggestions, SubThemeIds, ThemeMode, WorkspaceView, supported_project_name,
};
pub use preferences_store::{PreferencesChanged, PreferencesStore, Slice, observe_slice};
pub use settings_workspace_surface::{ComputerAction, SettingsEvent, SettingsWorkspaceSurface};
pub use sidebar::settings_sidebar_model::Page;
