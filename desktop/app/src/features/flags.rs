//! `src/features/flags`: the product decisions every account, Cloud and
//! other-computer surface reads (#83, #89).
//!
//! - `account_available`: this build offers a PuppyOne account (Settings >
//!   Account, session restore, PuppyOne compute). An account is not Cloud.
//! - `cloud_enabled`: the account is available and Cloud is enabled by
//!   default unless switched off (Computer Mode also requires Cloud).
//!   Cloud projects, the Cloud Computer and its Plan, sharing, first-run
//!   sign-in, the Homepage account status and marketplace template links
//!   follow this; while it is off nothing contacts Cloud except the account
//!   session itself.
//! - `computer_mode_enabled`: projects are framed as miniature Cloud and
//!   on-device computers (`useComputerModeEnabled`); it also shows the Cloud
//!   Computer screen without its own switch.
//! - `personal_computers_available`: account, deployment and build support for
//!   the owner's computer directory. Local inbound access uses a separate preference.
use crate::features::cloud::account::capabilities;
use crate::features::settings::PreferencesStore;
use gpui::{App, Entity};
use po_client::application::deployment::ComputerDirectories;

pub fn account_available(cx: &App) -> bool {
    crate::features::cloud::account::available(cx)
}
/// `usePaymentsExperience`: the single decision point for asking anyone for
/// money — the build offers an account and the user has not opted out.
pub fn payments_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    account_available(cx)
        && capabilities(cx).billing
        && preferences.read(cx).state.experimental.payments
}
/// Only for setup or sign-in affordances. Catalog reads, wake, and project
/// creation require an actual deployment offer and a current account.
pub fn cloud_setup_visible(cx: &App) -> bool {
    use crate::features::cloud::account;
    account::deployment(cx).cloud_setup_visible(account::has_account(cx))
}

pub fn cloud_sign_in_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    account_available(cx) && cloud_setup_visible(cx) && cloud_requested(preferences, cx)
}

fn cloud_compute_offered(cx: &App) -> bool {
    ComputerDirectories::offered(capabilities(cx)).cloud()
}
pub fn personal_screen_offered(cx: &App) -> bool {
    let caps = capabilities(cx);
    caps.personal_computers && caps.screen_relay
}
fn cloud_requested(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    let experimental = &preferences.read(cx).state.experimental;
    experimental.cloud_workspace || experimental.computer_mode
}
pub fn cloud_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    account_available(cx) && cloud_compute_offered(cx) && cloud_requested(preferences, cx)
}
pub fn cloud_screen_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    let experimental = &preferences.read(cx).state.experimental;
    cloud_enabled(preferences, cx)
        && capabilities(cx).cloud_screen
        && (experimental.cloud_computer_screen || experimental.computer_mode)
}
pub fn isolated_agent_sandboxes_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    cloud_enabled(preferences, cx)
        && capabilities(cx).isolated_agents
        && preferences
            .read(cx)
            .state
            .experimental
            .isolated_agent_sandboxes
}
pub fn cloud_computer_settings_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    cloud_screen_enabled(preferences, cx) || isolated_agent_sandboxes_enabled(preferences, cx)
}
/// `useComputerModeEnabled`: needs no account; on-device computers are local.
pub fn computer_mode_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    preferences.read(cx).state.experimental.computer_mode
}
/// Account discovery does not require a running local Server, any folder,
/// or the user's consent to receive connections on this computer.
pub fn personal_computers_available(cx: &App) -> bool {
    account_available(cx)
        && ComputerDirectories::offered(capabilities(cx)).personal()
        && rollout(cx)
}

#[cfg(not(test))]
fn rollout(_: &App) -> bool {
    po_client::server_access::AVAILABLE
}
#[cfg(test)]
fn rollout(cx: &App) -> bool {
    cx.try_global::<ComputersRollout>()
        .map_or(po_client::server_access::AVAILABLE, |gate| gate.0)
}
/// Exercise both release states in tests, independent of the build default.
#[cfg(test)]
struct ComputersRollout(bool);
#[cfg(test)]
impl gpui::Global for ComputersRollout {}
#[cfg(test)]
pub fn open_personal_computers_rollout(cx: &mut App) {
    cx.set_global(ComputersRollout(true));
}
#[cfg(test)]
pub fn close_personal_computers_rollout(cx: &mut App) {
    cx.set_global(ComputersRollout(false));
}

/// The settings switch is visible only where local mirroring is supported.
pub(crate) fn iphone_mirroring_available(_cx: &App) -> bool {
    #[cfg(any(test, feature = "dev-capture"))]
    if _cx.has_global::<crate::platform::iphone::TestPhone>() {
        return true;
    }
    crate::platform::iphone::available()
}

pub(crate) fn iphone_mirroring_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    preferences.read(cx).state.experimental.iphone_mirroring && iphone_mirroring_available(cx)
}

/// The device home and its keyboard routes follow the same window preference.
pub(crate) fn ade_overview_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    #[cfg(any(test, feature = "dev-capture"))]
    if cx.has_global::<OverviewFixture>() {
        return true;
    }
    preferences.read(cx).state.experimental.sidebar_computers
}

#[cfg(any(test, feature = "dev-capture"))]
struct OverviewFixture;
#[cfg(any(test, feature = "dev-capture"))]
impl gpui::Global for OverviewFixture {}
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) fn enable_overview_fixture(cx: &mut App) {
    cx.set_global(OverviewFixture);
}
