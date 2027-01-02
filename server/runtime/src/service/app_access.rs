//! Local Desktop control only. Bind even read requests to the active sign-in
//! and the registration it displayed. The Apps tunnel never dispatches edits.
use super::*;
use po_contracts::apps::access::Edit;
impl ServerService {
    pub(super) fn app_access(&self, params: &Value) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let owner = services
            .identity
            .existing_for(&session.user_id)
            .ok_or(SHARING_UNAVAILABLE)?;
        if self.authority != super::super::access::AgentAuthority::PersonalOwner
            || !self.personal_device_available()
            || params["accountId"] != session.user_id
            || params["generation"] != session.session_generation
            || params["device"] != owner.device_id
            || person.session().as_ref() != Some(&session)
        {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let edit: Edit =
            serde_json::from_value(params["edit"].clone()).map_err(|_| "Invalid decision.")?;
        let revision = params["revision"].as_u64().ok_or("Missing revision.")?;
        let enable = matches!(edit, Edit::Requests(true));
        let state = self
            .local_apps()
            .ok_or(SHARING_UNAVAILABLE)?
            .access(&owner.account_id, &owner.device_id, revision, edit)
            .map_err(|e| e.code())?;
        if enable
            && !self.sharing().paused
            && services.presence.lock().unwrap().as_ref() == Some(&owner)
            && services
                .ssh
                .lock()
                .unwrap()
                .as_ref()
                .is_none_or(|ssh| ssh.apps.is_none())
        {
            // Rebuild only a presence-only or previously Apps-less endpoint.
            services.connector.stop();
            self.connect_active(&services);
        }
        serde_json::to_value(state).map_err(|e| e.to_string())
    }
}
