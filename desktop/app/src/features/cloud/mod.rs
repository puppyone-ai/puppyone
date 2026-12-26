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
mod organizations;
mod repository;
mod screen;
mod workspace_agents;
mod workspace_presence;

#[cfg(test)]
pub use agent::CLOUD_AGENT_LABEL as HOSTED_AGENT_LABEL;
#[allow(unused_imports)]
pub use agent::{CloudComputerChats, hosted_installation};
#[allow(unused_imports)]
pub use agent_compute::{
    OpenSignIn, StatusRow, cloud_active_installation, cloud_session_menu, cloud_status_row_model,
    cloud_trigger_summary, cloud_visible_installations, global_computer_agents,
    render_cloud_status_row, retained_computer_chat,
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
pub use organizations::{
    CloudOrganizations, Status as MachinesStatus, active as active_organization,
    current as current_memberships, global as global_machines, mark as machine_mark,
    name as machine_name, read as global_machines_read, switch as switch_organization,
};
pub use repository::RepositoryCloud;
pub use screen::{CloudScreen, CloudScreenEvent, Glance, ScreenLayout, ScreenState};
#[cfg(test)]
pub use workspace_agents::Invite;
#[cfg(feature = "dev-capture")]
pub use workspace_agents::lab_client as lab_agents_client;
pub use workspace_agents::{CloudAgents, CopyStatus, InvitePhase, Opener, status as agent_status};
pub use workspace_presence::CloudPresence;

#[cfg(test)]
pub(crate) use catalog::projects_in;
