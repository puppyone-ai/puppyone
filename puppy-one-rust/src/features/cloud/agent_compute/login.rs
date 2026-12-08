//! OAuth login (browser PKCE loopback + RFC 8628 device-code) and cloud-VM
//! logout flows on [`PersonalAgentStore`].

use super::errors::{format_api_error, format_oauth_error, is_not_running_conflict};
use super::loopback_relay::{
    LoopbackRelayError, OAuthFlowError, complete_oauth_via_loopback, poll_device_code_auth,
};
use super::store::{PersonalAgentStore, PersonalVmState, open_and_wait_until_running};
use crate::cloud::auth::Cancellation;
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, CloudCliAuthMethod};
use gpui::*;
use std::time::Duration;

const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);
const DEVICE_AUTH_TIMEOUT: Duration = Duration::from_secs(900);
#[cfg(not(test))]
const DEVICE_AUTH_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// In-flight OAuth state for one CLI inside a Cloud Project's Personal Agent VM.
#[derive(Clone)]
pub struct ActiveOAuthFlow {
    pub cli: CliAgentId,
    #[allow(dead_code)]
    pub method: CloudCliAuthMethod,
    pub cancel: Cancellation,
    pub auth_url: Option<String>,
    pub user_code: Option<String>,
}

impl PersonalAgentStore {
    /// Starts browser PKCE OAuth for `cli` inside the caller's own Personal
    /// Agent VM via [`Self::start_oauth_login_with_method`].
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn start_oauth_login(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        self.start_oauth_login_with_method(project_id, cli, CloudCliAuthMethod::Loopback, cx);
    }

    /// Starts an isolated cloud-VM OAuth login (`device_code` or `loopback` PKCE)
    /// for `cli` inside the caller's own Personal Agent VM.
    pub fn start_oauth_login_with_method(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        method: CloudCliAuthMethod,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if let Some(prev) = entry.auth_in_flight.take() {
            prev.cancel.cancel();
        }
        let cancel = Cancellation::default();
        let vm_running = entry.is_vm_running();
        entry.auth_in_flight = Some(ActiveOAuthFlow {
            cli,
            method,
            cancel: cancel.clone(),
            auth_url: None,
            user_code: None,
        });
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        #[cfg(test)]
        let browser_opener = self.browser_opener.clone();
        let project_bg = project.clone();
        let client_start = client.clone();
        let cancel_start = cancel.clone();
        let requested_method = match method {
            CloudCliAuthMethod::DeviceCode => Some(CloudCliAuthMethod::DeviceCode),
            CloudCliAuthMethod::Loopback => None,
        };
        let start_task = cx.background_executor().spawn(async move {
            let mut woken = if vm_running {
                None
            } else {
                Some(
                    open_and_wait_until_running(&client_start, &project_bg)
                        .map_err(OAuthFlowError::Api)?,
                )
            };
            if cancel_start.is_cancelled() {
                return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
            }
            let start =
                match client_start.start_auth_with_method(&project_bg, cli, requested_method) {
                    Ok(start) => start,
                    Err(ref err) if is_not_running_conflict(err) => {
                        // The Personal Agent VM may have auto-paused since the client cached
                        // `Running`: transparently wake it and retry start_auth once.
                        let wb = open_and_wait_until_running(&client_start, &project_bg)
                            .map_err(OAuthFlowError::Api)?;
                        woken = Some(wb);
                        if cancel_start.is_cancelled() {
                            return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
                        }
                        client_start
                            .start_auth_with_method(&project_bg, cli, requested_method)
                            .map_err(OAuthFlowError::Api)?
                    }
                    Err(err) => return Err(OAuthFlowError::Api(err)),
                };
            Ok((woken, start))
        });

        cx.spawn(async move |this, cx| {
            let start_result = start_task.await;
            let (woken, start) = match start_result {
                Ok(pair) => pair,
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        let entry = s.projects.entry(project.clone()).or_default();
                        if entry
                            .auth_in_flight
                            .as_ref()
                            .is_some_and(|active| active.cli == cli)
                        {
                            entry.auth_in_flight = None;
                        }
                        if !matches!(err, OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) {
                            if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api))
                            {
                                entry.vm_state = PersonalVmState::Idle;
                            }
                            entry.last_error = Some(format_oauth_error(err));
                        }
                        entry.sign_in_requested = None;
                        cx.notify();
                    });
                    return;
                }
            };

            let is_device_code = start.mode == "device_code"
                && start
                    .user_code
                    .as_deref()
                    .is_some_and(|c| !c.trim().is_empty());

            // Publish the live challenge (e.g. RFC 8628 one-time user_code & URL)
            // into UI state immediately and open the verification page.
            let mut browser_open_err: Option<String> = None;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                if let Some(wb) = woken.clone() {
                    entry.vm_state = PersonalVmState::Running(wb);
                }
                if let Some(active) = entry.auth_in_flight.as_mut()
                    && active.cli == cli
                {
                    active.auth_url = start.auth_url.clone();
                    active.user_code = start.user_code.clone();
                }
                if is_device_code {
                    if let Some(code) = start.user_code.as_deref().filter(|c| !c.trim().is_empty()) {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.to_owned()));
                    }
                    if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
                        #[cfg(test)]
                        let opened = if let Some(opener) = &browser_opener {
                            opener(url)
                        } else {
                            crate::platform::desktop::open_url(url)
                        };
                        #[cfg(not(test))]
                        let opened = crate::platform::desktop::open_url(url);
                        if let Err(err) = opened {
                            browser_open_err = Some(err);
                        }
                    }
                }
                cx.notify();
            });

            if let Some(err) = browser_open_err {
                let _ = this.update(cx, |s, cx| {
                    let entry = s.projects.entry(project.clone()).or_default();
                    if entry
                        .auth_in_flight
                        .as_ref()
                        .is_some_and(|active| active.cli == cli)
                    {
                        entry.auth_in_flight = None;
                    }
                    entry.last_error = Some(format_oauth_error(OAuthFlowError::BrowserOpen(err)));
                    entry.sign_in_requested = None;
                    cx.notify();
                });
                return;
            }

            let project_finish = project.clone();
            let finish_task = cx.background_executor().spawn(async move {
                if is_device_code {
                    #[cfg(test)]
                    let poll_interval = Duration::from_millis(20);
                    #[cfg(not(test))]
                    let poll_interval = DEVICE_AUTH_POLL_INTERVAL;
                    let status = poll_device_code_auth(
                        &client,
                        &project_finish,
                        cli,
                        &start.session_id,
                        DEVICE_AUTH_TIMEOUT,
                        poll_interval,
                        &cancel,
                    )?;
                    return Ok::<bool, OAuthFlowError>(status.is_logged_in());
                }
                if start.callback_port.is_none() {
                    if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
                        let _ = crate::platform::desktop::open_url(url);
                    }
                    return Err(OAuthFlowError::UnsupportedMode(start.mode));
                }
                let completed = complete_oauth_via_loopback(
                    &client,
                    &project_finish,
                    cli,
                    &start,
                    OAUTH_TIMEOUT,
                    &cancel,
                    move |url| {
                        #[cfg(test)]
                        if let Some(opener) = &browser_opener {
                            return opener(url);
                        }
                        crate::platform::desktop::open_url(url)
                    },
                )?;
                Ok::<bool, OAuthFlowError>(completed.is_logged_in())
            });

            let result = finish_task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                let still_matching = entry
                    .auth_in_flight
                    .as_ref()
                    .is_some_and(|active| active.cli == cli);
                if still_matching {
                    entry.auth_in_flight = None;
                }
                match result {
                    Ok(logged_in) => {
                        if logged_in {
                            entry.last_error = None;
                            s.refresh_agents(&project, cx);
                            return;
                        }
                        entry.last_error = Some(
                            t("cloud.agentCompute.error.authStillLoggedOut").to_owned(),
                        );
                    }
                    Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) => {
                        // Cancelled or superseded by a newer sign-in; keep UI clean.
                    }
                    Err(err) => {
                        if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api))
                        {
                            entry.vm_state = PersonalVmState::Idle;
                        }
                        entry.last_error = Some(format_oauth_error(err));
                    }
                }
                if still_matching {
                    entry.sign_in_requested = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancels any in-flight OAuth listener or device-code poller for `project_id`.
    pub fn cancel_oauth_login(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.projects.get_mut(project_id) {
            entry.sign_in_requested = None;
            if let Some(active) = entry.auth_in_flight.take() {
                active.cancel.cancel();
            }
            cx.notify();
        }
    }

    /// Signs out and removes stored credentials for `cli` strictly inside the
    /// caller's Personal Agent VM (never touches the user's local machine).
    pub fn logout_cli(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry.logging_out == Some(cli) {
            return;
        }
        if let Some(active) = entry.auth_in_flight.take() {
            active.cancel.cancel();
        }
        entry.logging_out = Some(cli);
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { client.logout_agent(&project_bg, cli) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                if entry.logging_out == Some(cli) {
                    entry.logging_out = None;
                }
                match result {
                    Ok(done) if done.is_logged_out() => {
                        entry.last_error = None;
                        entry.selected_models.remove(&cli);
                        if let Some(agent) = entry.agents.iter_mut().find(|a| a.id == cli.as_str())
                        {
                            agent.auth_state = if done.auth_state.is_empty() {
                                "needs_auth".to_owned()
                            } else {
                                done.auth_state
                            };
                            agent.account = None;
                            agent.models.clear();
                        }
                    }
                    Ok(_) => {
                        entry.last_error =
                            Some(t("cloud.agentCompute.error.logoutStillSignedIn").to_owned());
                    }
                    Err(err) => {
                        entry.last_error = Some(format_api_error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
