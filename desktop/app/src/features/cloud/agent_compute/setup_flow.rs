//! "Sign in once and it works": one request that wakes the computer, installs
//! the CLI, and starts the sign-in that needs the least from the person.
//!
//! [`PersonalAgentStore::request_sign_in`] records the intent; every lifecycle
//! step that finishes (wake, discovery, install, sign-in) calls
//! [`PersonalAgentStore::advance_setup`], which takes the next step until the
//! CLI is signed in. A failure drops the intent so nothing retries on its own;
//! the status row's Retry asks again.
//!
//! Waking and installing need no intent: choosing a CLI already starts them
//! ([`PersonalAgentStore::select_agent`]); only the sign-in waits for a click.

use super::readiness::preferred_auth_method;
use super::store::{PersonalAgentStore, PersonalVmState};
use crate::workspace::cloud::agent_compute_api::CliAgentId;
use gpui::*;

impl PersonalAgentStore {
    /// The person asked to use `cli` on this computer: drive wake → install →
    /// sign-in. While a sign-in is already waiting on the
    /// browser, opens its page again instead of starting over.
    pub fn request_sign_in(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry
            .auth_in_flight
            .as_ref()
            .is_some_and(|active| active.cli == cli)
        {
            self.reopen_sign_in_page(project_id, cx);
            return;
        }
        entry.sign_in_requested = Some(cli);
        entry.last_error = None;
        if matches!(entry.vm_state, PersonalVmState::Error(_)) {
            entry.vm_state = PersonalVmState::Idle;
        }
        cx.notify();
        self.advance_setup(project_id, cx);
    }

    /// Takes the next step toward a signed-in `sign_in_requested` CLI, if any.
    /// Safe to call after every lifecycle change; does nothing while a step is
    /// still running. Drops the intent once signed in, or on any failure, so a
    /// later background refresh never reopens a sign-in page on its own.
    pub(super) fn advance_setup(&mut self, project_id: &str, cx: &mut Context<Self>) {
        enum Next {
            Done,
            Wait,
            Wake,
            Discover,
            Install(CliAgentId),
            SignIn(CliAgentId),
        }
        let next = match self.projects.get(project_id) {
            None => Next::Done,
            Some(entry) => match entry.sign_in_requested {
                None => Next::Done,
                Some(cli) => {
                    let discovered = entry.discovered_cli(cli);
                    if discovered.is_some_and(|a| a.is_logged_in()) || entry.last_error.is_some() {
                        Next::Done
                    } else if entry.auth_in_flight.is_some()
                        || entry.installing.is_some()
                        || entry.logging_out.is_some()
                        || entry.is_busy_loading()
                    {
                        Next::Wait
                    } else if matches!(entry.vm_state, PersonalVmState::Unsupported) {
                        Next::Done
                    } else if !entry.is_vm_running() {
                        Next::Wake
                    } else {
                        match discovered {
                            None if !entry.discovered => Next::Discover,
                            None => Next::Done,
                            Some(agent) if !agent.installed && agent.installable => {
                                Next::Install(cli)
                            }
                            Some(agent) if !agent.installed => Next::Done,
                            Some(agent) if agent.is_auth_unknown() => Next::Discover,
                            Some(_) => Next::SignIn(cli),
                        }
                    }
                }
            },
        };
        match next {
            Next::Done => {
                if let Some(entry) = self.projects.get_mut(project_id)
                    && entry.sign_in_requested.take().is_some()
                {
                    cx.notify();
                }
            }
            Next::Wait => {}
            Next::Wake => self.ensure_ready(project_id, cx),
            Next::Discover => self.refresh_agents(project_id, cx),
            Next::Install(cli) => self.install_cli(project_id, cli, cx),
            Next::SignIn(cli) => {
                let method = preferred_auth_method(
                    cli,
                    self.projects
                        .get(project_id)
                        .and_then(|entry| entry.discovered_cli(cli)),
                );
                self.start_oauth_login_with_method(project_id, cli, method, cx);
            }
        }
    }

    /// Opens the waiting sign-in page again (the person closed the tab) and
    /// puts its one-time code back on the clipboard.
    pub fn reopen_sign_in_page(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let Some(active) = self
            .projects
            .get(project_id)
            .and_then(|entry| entry.auth_in_flight.clone())
        else {
            return;
        };
        if let Some(code) = active
            .user_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_owned()));
        }
        if let Some(url) = active
            .auth_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            let opened = self.open_browser(url);
            if let Err(err) = opened
                && let Some(entry) = self.projects.get_mut(project_id)
            {
                entry.last_error = Some(super::errors::format_oauth_error(
                    super::loopback_relay::OAuthFlowError::BrowserOpen(err),
                ));
                cx.notify();
            }
        }
    }

    /// The status row's Retry: asks again for the sign-in when the CLI is not
    /// signed in, else re-reads the computer.
    pub fn retry_setup(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let signed_in = self
            .projects
            .get(project_id)
            .is_some_and(|entry| entry.is_cli_logged_in(cli));
        if signed_in {
            if let Some(entry) = self.projects.get_mut(project_id) {
                entry.last_error = None;
            }
            if self.is_vm_running(project_id) {
                self.refresh_agents(project_id, cx);
            } else {
                self.ensure_ready(project_id, cx);
            }
            return;
        }
        self.request_sign_in(project_id, cli, cx);
    }
}
