//! PuppyOne's application layer: everything the apps decide that is not a
//! view. The desktop app (`po-app`) and the phone bridge (`po-mobile`) both
//! sit on it, so a rule written here is the same rule on every screen.
//!
//! The name is historical. The crate began as the chat session's logic, and
//! chats are still most of it, but it now holds every UI-free part of the
//! product that sits above the Cloud and file APIs (`po-workspace`) and the
//! Agent CLIs' adapters (`po-agent`):
//! - `features::chat_session::{domain, session}`: the chat itself. Chat
//!   policy, timeline, GFM Markdown AST and reference classifier, turn rows,
//!   tool-step folding, presentation models, and the unified session
//!   controller every chat view drives.
//! - `features::session_ports` and `features::session_transport`: where a
//!   chat runs, one port each.
//!   - `cloud_hosted`: the Cloud's own Agent. Its per-computer `Hub`, the
//!     app's warm Hubs (`HubPool`), and one computer's whole chat list
//!     (`computer_chats`).
//!   - `cloud_byo`: the user's own CLIs on a cloud computer. `PersonalAgents`
//!     (sans-IO CLI lifecycle, device-code / loopback sign-in), the local
//!     chat index, `restore_record`, and the turn starter.
//!   - `local`: this computer; the Agent engine runs in this process.
//!   - `remote_host`: another computer, over SSH.
//!   - `memory`: in memory; the reference the conformance suite checks
//!     every other port against, and what chat tests drive.
//! - `features::cloud`: when to wake a computer (`wake_policy`), and six
//!   sans-IO Cloud stores (`machines_store`, `home_details_store`,
//!   `billing_store`, `appearance_outbox`, `workspace_agents_store`,
//!   `chat_apps_store`).
//! - `features::hosts::agent_executor`: runs Agents for another computer,
//!   bridging `po-workspace`'s `HostAgentExecutor` to `po-agent`.
//! - `features::settings` and `features::create_new`: persisted
//!   `Preferences`, `workspace_config`, `AgentRoutePreference`, and the
//!   create menu's settings and drafts.
//!
//! What stays out: anything that paints, lays out or takes gestures (desktop/,
//! the phone apps), OS calls (`po-platform`) and wire calls (`po-workspace`).
//! A rule both apps need belongs here, not in `desktop/app` or
//! `mobile/bridge`. `tools/check-core-dependencies.py` and the phone-target
//! CI job keep GPUI and the desktop out of this crate's tree.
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
pub(crate) use po_providers::agent;
pub(crate) use po_contracts::{clock, file_kind, model, text, ui_preferences, wake};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_workspace::{cloud, workspace};
