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
//! - `host_devices_available`: the account is available and this build
//!   passes the Other computers release gate (`hosts::AVAILABLE`, closed in
//!   v0.4.4); the experiment's switch shows only then.
//! - `host_devices_enabled`: Other computers is available and the user
//!   turned it on: the owner's other computers on the Homepage and opening
//!   this computer's folders to them.
use crate::features::cloud::account::capabilities;
use crate::features::settings::PreferencesStore;
use gpui::{App, Entity};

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
pub fn cloud_compute_offered(cx: &App) -> bool {
    capabilities(cx).cloud_computers
}
pub fn personal_screen_offered(cx: &App) -> bool {
    let caps = capabilities(cx);
    caps.personal_computers && caps.screen_relay
}
pub fn cloud_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    let experimental = &preferences.read(cx).state.experimental;
    account_available(cx)
        && capabilities(cx).cloud_computers
        && (experimental.cloud_workspace || experimental.computer_mode)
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
/// `useHostDevicesAvailable`: the release gate is independent of a saved
/// experiment choice.
pub fn host_devices_available(cx: &App) -> bool {
    account_available(cx) && capabilities(cx).personal_computers && rollout(cx)
}
/// Enable personal discovery and ask this desktop's Host to offer home on
/// first use. Existing path choices and withdrawals stay authoritative.
pub fn host_devices_enabled(preferences: &Entity<PreferencesStore>, cx: &App) -> bool {
    host_devices_available(cx) && preferences.read(cx).state.experimental.host_devices
}

#[cfg(not(test))]
fn rollout(_: &App) -> bool {
    crate::workspace::hosts::AVAILABLE
}
#[cfg(test)]
fn rollout(cx: &App) -> bool {
    cx.try_global::<HostDevicesRollout>()
        .map_or(crate::workspace::hosts::AVAILABLE, |gate| gate.0)
}
/// Exercise both release states in tests, independent of the build default.
#[cfg(test)]
struct HostDevicesRollout(bool);
#[cfg(test)]
impl gpui::Global for HostDevicesRollout {}
#[cfg(test)]
pub fn open_host_devices_rollout(cx: &mut App) {
    cx.set_global(HostDevicesRollout(true));
}
#[cfg(test)]
pub fn close_host_devices_rollout(cx: &mut App) {
    cx.set_global(HostDevicesRollout(false));
}

/// ADE starts on a computer. Keep Home out of every sidebar layout and
/// command route until the overview is available again.
pub(crate) fn ade_overview_enabled(_cx: &App) -> bool {
    #[cfg(any(test, feature = "dev-capture"))]
    if _cx.has_global::<OverviewFixture>() {
        return true;
    }
    false
}

#[cfg(any(test, feature = "dev-capture"))]
struct OverviewFixture;
#[cfg(any(test, feature = "dev-capture"))]
impl gpui::Global for OverviewFixture {}
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) fn enable_overview_fixture(cx: &mut App) {
    cx.set_global(OverviewFixture);
}
