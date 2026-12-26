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
//!   - `cloud_computer`: the person's cloud computer (built-in PuppyOne Agent
//!     and pinned CLIs) reached through its PuppyOne Server (`ComputerAgents`,
//!     `CloudComputerSessionPort`, `reach`, `wake`).
//!   - `local`: this computer; the Agent engine runs in this process.
//!   - `remote_host`: another computer, over SSH.
//!   - `memory`: in memory; the reference the conformance suite checks
//!     every other port against, and what chat tests drive.
//! - `features::cloud`: when to wake a computer (`wake_policy`), and six
//!   sans-IO Cloud stores (`machines_store`, `home_details_store`,
//!   `billing_store`, `appearance_outbox`, `workspace_agents_store`,
//!   `chat_apps_store`).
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
//! (`crate::features::chat_session::domain`, `…::session_ports::cloud_computer`),
//! so each module path still names one file.

/// `crate::features::…` (`src/features`).
pub mod features {
    pub mod machine_directory;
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

    /// `crate::features::local_agents` (`src/features/local_agents`): engine-free
    /// local installation discovery & terminal launch contracts.
    pub mod local_agent_ports;

    /// `crate::features::session_ports` (`src/features/session_ports`).
    pub mod session_ports {
        pub mod cloud_computer;
        pub mod host;
        pub mod local;
        pub mod memory;
        pub mod remote_host;

        // The names this crate reads from the session_ports facade.
        pub use host::{Channel1Connector, AgentClient, ServerHistorySource};
        pub use memory::{
            MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
        };
        pub use remote_host::RemoteAgentSessionPort;
    }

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
// `agent` is the Agent contract: the client speaks Channel 1 to ServerConnections and
// never links `po-agent` or `po-providers` (even in tests or `dev-capture`).
pub(crate) mod agent {
    #[allow(unused_imports)]
    pub use po_contracts::agent::{agent_error, contract};
}
pub(crate) use po_contracts::{clock, file_kind, model, text, ui_preferences, wake};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_workspace::{cloud, workspace};
