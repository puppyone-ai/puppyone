//! PuppyOne Session: UI-free chat, session, cloud-store, and settings logic
//! shared between the desktop app and the mobile bridge:
//! - `features::chat_session::{domain, session}`: chat policy, timeline,
//!   GFM Markdown AST and reference classifier, turn rows, tool-step folding,
//!   presentation models, and the unified session controller.
//! - `features::session_ports::{cloud_hosted, cloud_byo, local, remote_host, memory}`
//!   and `features::session_transport`: all five session ports, including
//!   `cloud_byo::agent_compute` (`PersonalAgents` sans-IO CLI lifecycle state
//!   machine, device-code / loopback sign-in, and BYO turn starter).
//! - `features::hosts::agent_executor`: remote-host agent executor bridging
//!   `po-workspace`'s `HostAgentExecutor` to `po-agent`.
//! - `features::cloud`: compute `wake_policy` and six sans-IO cloud stores
//!   (`machines_store`, `home_details_store`, `billing_store`,
//!   `appearance_outbox`, `workspace_agents_store`, `chat_apps_store`).
//! - `features::settings` and `features::create_new`: persisted `Preferences`,
//!   `workspace_config`, `AgentRoutePreference`, and create-menu settings/drafts.
//!
//! The folders keep the module paths the app has always used
//! (`crate::features::chat_session::domain`, `…::session_ports::cloud_hosted`),
//! so each module path still names one file.

/// `crate::features::…` (`src/features`).
pub mod features {
    /// `crate::features::chat_session` (`src/features/chat_session`): the
    /// logic half; the views stay in desktop.
    pub mod chat_session {
        pub mod domain;
        pub mod session;

        // The names this crate reads from the chat_session facade.
        pub use domain::backend_routing::{list_agent_runtimes, list_enabled_agent_runtimes};
        pub use domain::chat_policy::{ComputeSnapshot, ManagedCompute};
        pub use domain::history_source::{
            ConversationHistorySource, ConversationHistoryState, NativeScanContinuation,
        };
        pub use domain::seeded::mime_for;
        pub use domain::session_controls::QuestionResolution;
        #[cfg(any(test, feature = "test-support"))]
        pub use domain::ui_state::AgentTimelineScrollAnchor;
        pub use domain::ui_state::AgentViewportGeometry;
        pub use session::{HistoryLoad, PortHistory, history_row, history_state};
    }

    /// `crate::features::cloud` (`src/features/cloud`): Cloud-plane policies
    /// and sans-IO state machines shared with mobile.
    pub mod cloud {
        pub mod appearance_outbox;
        pub mod billing_store;
        pub mod chat_apps_store;
        pub mod home_details_store;
        pub mod machines_store;
        pub mod wake_policy;
        pub mod workspace_agents_store;

        pub use wake_policy::{
            ComputePlaneSnapshot, ComputeSurface, WakeDecision, WakeReason, decide_wake,
            surface_needs_compute,
        };
    }

    /// `crate::features::create_new` (`src/features/create_new`): pure menu
    /// entry registry, name normalizer, and layout settings persisted inside
    /// preferences.
    pub mod create_new {
        pub mod create_entry_draft;
        pub mod create_entry_menu_registry;
        mod menu_preferences;

        pub use create_entry_menu_registry::{Entry, MenuSettings, Placement};
    }

    /// `crate::features::hosts` (`src/features/hosts`): remote-host agent
    /// executor wiring `po-workspace`'s `HostAgentExecutor` to `po-agent`.
    pub mod hosts {
        pub mod agent_executor;

        pub use agent_executor::{
            HOST_VIRTUAL_WINDOW_ID, HostRuntimeDriver, RuntimeHostAgentExecutor,
            build_runtime_host_agent_executor, build_window_host_agent_executor,
        };
    }

    /// `crate::features::session_ports` (`src/features/session_ports`).
    pub mod session_ports {
        pub mod cloud_byo;
        pub mod cloud_hosted;
        pub mod local;
        pub mod memory;
        pub mod remote_host;

        // The names this crate reads from the session_ports facade.
        pub use cloud_byo::list as list_byo_sessions;
        pub use cloud_hosted::project_cloud_agent_runs_with_context;
        pub use local::UiRuntime;
        pub use memory::{
            MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
        };
        pub use remote_host::RemoteAgentSessionPort;
    }

    /// `crate::features::session_transport` (`src/features/session_transport`).
    pub mod session_transport;

    /// `crate::features::settings` (`src/features/settings`): preference
    /// models, routing preferences, and `.puppyone/workspace.json` config.
    pub mod settings {
        pub mod agent_routing_preferences;
        pub mod preference_types;
        pub mod workspace_config;

        pub use agent_routing_preferences::AgentRoutePreference;
        pub use preference_types::Preferences;
    }
}

// The modules below this crate, under the names the sources use.
// `agent` is po-agent's: its `contract` is po-contracts' own.
pub(crate) use po_agent::agent;
pub(crate) use po_contracts::{clock, file_kind, model, text, ui_preferences, wake};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_workspace::{cloud, workspace};
