//! Cloud as the window offers it: the signed-in account, the Projects
//! catalog and the spaces they live in, the first publication, a hosted
//! Project's Agents and its hosted Agent and a checkout's association. The Cloud client
//! underneath (sign-in broker, publication journal) is [`crate::cloud`].
//!
//! [`account`] is the account's public face (sign-in, status, the broker
//! and binding); everything else is reached through these exports.
pub mod account;
pub(crate) mod agent;
pub mod agent_compute;
mod billing;
mod catalog;
mod chat_apps;
mod clients;
mod home_details_cache;
mod machines;
mod publish;
mod repository;
mod screen;
mod workspace_agents;
mod workspace_presence;

#[allow(unused_imports)]
pub use crate::features::session_ports::{
    ByoSessionRecord, ByoSessionSummary, CloudByoSessionPort, CloudHostedSessionPort, Hub,
    is_byo_retained, is_byo_session_id,
};
#[cfg(test)]
pub use crate::features::session_ports::{
    HOSTED_AGENT_LABEL, clear_byo_memory as byo_store_clear_memory_for_test,
    save_byo_session as byo_store_save_for_test,
};
#[allow(unused_imports)]
pub use agent::{HostedChats, hosted_installation};
#[allow(unused_imports)]
pub use agent_compute::{
    CloudStatusRow, PersonalAgentSelection, cli_runtime, cloud_active_installation,
    cloud_byo_agent_from_installation_id, cloud_session_menu, cloud_status_row_model,
    cloud_trigger_summary, cloud_visible_installations, global_personal_agent,
    render_cloud_status_row,
};
pub use billing::{
    PlanSnapshot, cached as cached_billing, fetch as fetch_billing, namespace as billing_namespace,
    settle as settle_billing,
};
pub use catalog::{
    CloudCatalog, CreatingCloudMachine, State as CatalogState, global as global_catalog,
    log_appearance_save_failed, log_appearance_saved, owner_of,
};
#[cfg(feature = "dev-capture")]
pub use chat_apps::lab_client as lab_chats_client;
pub use chat_apps::{
    AddFlow, CloudChats, FlowError, NAME_MAX as CHAT_NAME_MAX, SlackInstallFailure,
    Stage as ChatStage, global_sessions as global_chat_sessions,
    platform_logo as chat_platform_logo, platform_name as chat_platform_name,
    read_global_sessions as read_global_chat_sessions,
};
#[allow(unused_imports)]
pub use clients::personal_agent_client;
pub use clients::{agents_client, billing_client, services_client};
pub use home_details_cache::{
    CachedFilePreview, CachedProjectAgent, DETAILS_CONCURRENCY, HomeDetailsCache,
    global_home_details, now_millis as home_details_now_millis, read_home_details,
};
pub use machines::{
    CloudMachines, Status as MachinesStatus, global as global_machines, mark as machine_mark,
    name as machine_name, read as global_machines_read,
};
#[cfg(test)]
pub use publish::install_factory;
#[cfg(test)]
pub(crate) use publish::states as publish_states;
pub use publish::{CloudPublish, HeaderStatus, Organizations, format_transfer};
pub use repository::RepositoryCloud;
pub use screen::{CloudScreen, CloudScreenEvent, ScreenLayout, ScreenState};
#[cfg(test)]
pub use workspace_agents::Invite;
#[cfg(feature = "dev-capture")]
pub use workspace_agents::lab_client as lab_agents_client;
pub use workspace_agents::{CloudAgents, CopyStatus, InvitePhase, Opener, status as agent_status};
pub use workspace_presence::CloudPresence;
