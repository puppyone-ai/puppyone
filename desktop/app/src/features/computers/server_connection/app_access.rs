use super::*;
use po_contracts::apps::access::{Edit, State};

#[derive(Default)]
pub(super) struct Access {
    state: Option<State>,
    pending: bool,
    failed: bool,
    last: Option<std::time::Instant>,
}

impl LocalServerConnection {
    pub(crate) fn access_state(&self, cx: &App) -> (Option<&State>, bool, bool) {
        let state = self.app_access.state.as_ref().filter(|state| {
            self.authorized_session(cx)
                .is_some_and(|b| b.user == state.account.to_string())
                && super::super::current(cx).and_then(|d| d.this_device())
                    == Some(state.device.to_string().as_str())
        });
        (state, self.app_access.pending, self.app_access.failed)
    }

    pub(crate) fn refresh_access(&mut self, cx: &mut Context<Self>) {
        if !self.app_access.pending
            && self
                .app_access
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(4))
        {
            self.change_access(String::new(), 0, Edit::Read, cx);
        }
    }
    pub(crate) fn change_access(
        &mut self,
        expected: String,
        revision: u64,
        edit: Edit,
        cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.authorized_session(cx) else {
            return;
        };
        let Some(device) = super::super::current(cx)
            .and_then(|d| d.this_device())
            .map(str::to_string)
        else {
            return;
        };
        if self.app_access.pending
            || (!matches!(edit, Edit::Read)
                && (device != expected
                    || self
                        .access_state(cx)
                        .0
                        .is_none_or(|s| s.revision != revision)))
        {
            return;
        }
        self.app_access.pending = true;
        self.app_access.last = Some(std::time::Instant::now());
        let cmd = LocalCommand::AppAccess {
            session: registration(&binding, &self.name),
            device: device.clone(),
            revision,
            edit,
        };
        self.call(cmd, cx, move |s, result, _cx| {
            if s.lent.as_ref().and_then(Option::as_ref) != Some(&binding) {
                return;
            }
            s.app_access.pending = false;
            let reply = result
                .ok()
                .and_then(|v| serde_json::from_value::<State>(v).ok())
                .filter(|r| {
                    r.device.to_string() == device && r.account.to_string() == binding.user
                });
            s.app_access.failed = reply.is_none();
            s.app_access.state = reply;
        });
        cx.notify();
    }
}
