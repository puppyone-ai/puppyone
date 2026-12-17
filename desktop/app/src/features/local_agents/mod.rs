//! Local Agents (`features/local-agents`): installing and activating an
//! Agent CLI on this computer ([`setup`]: the activation store, the setup
//! section in Settings and the workbench launcher, the activation dialog)
//! and the Settings page that lists the detected Agents with their Hooks
//! ([`settings`]), and the chat runtimes of the detected Agents.
mod chat_recipes;
mod discovery;
pub(crate) use discovery::{
    Installations, existing_store as existing_installation_store, store as installation_store,
};
mod model_book;
mod sign_in;
pub(crate) use model_book::{Access as AgentAccess, ModelBook, agent_model_book};
pub(crate) use sign_in::sign_in_args;
mod settings;
mod setup;

pub use chat_recipes::{
    agent_chat_runtime_id, hidden_agent_chat_runtime_ids, local_agent_chat_recipes,
    local_agent_id_for_agent_chat_runtime,
};
pub use settings::AgentSettings;
pub use setup::{
    InstallationsChanged, Offer, Presentation, SetupSection, recheck_install, start_install,
    stop_install,
    store as activation_store,
};
