//! Only this Server can publish directory metadata under its registration.
//! Acknowledgement confers no permission to open or control the resource.
use super::{ServerService, platform};
use po_contracts::attached_devices::{Action, AttachmentChange};
use serde_json::{Value, json};

impl ServerService {
    pub(super) fn change_attachment(&self, params: &Value) -> Result<Value, String> {
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let change: AttachmentChange =
            serde_json::from_value(params["change"].clone()).map_err(|_| "Invalid attachment.")?;
        let owner = services
            .identity
            .existing_for(&session.user_id)
            .ok_or("Missing registration.")?;
        if self.authority != super::super::access::AgentAuthority::PersonalOwner
            || params["accountId"] != session.user_id
            || params["generation"] != session.session_generation
            || change.registration.to_string() != owner.device_id
            || !change.attachment.valid_on(platform())
        {
            return Err("Invalid local attachment or registration.".into());
        }
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let mut body = json!(change.attachment);
        body["action"] = json!(change.action);
        body["timestamp"] = json!(timestamp);
        let message = format!(
            "puppyone-attachment-v1\n{}\n{}\n{}\n{}\n{}\n{}\n{timestamp}\n{}",
            owner.account_id,
            owner.device_id,
            change.attachment.id.0,
            body["action"].as_str().unwrap(),
            body["kind"].as_str().unwrap(),
            body["adapter"].as_str().unwrap(),
            change.attachment.name
        );
        body["signature"] = json!(services.identity.sign(&owner, &message)?);
        let reply = person.api(
            "POST",
            &format!("/hosts/devices/{}/attachments", owner.device_id),
            Some(body),
        )?;
        if person.session().as_ref() != Some(&session)
            || reply["id"] != json!(change.attachment.id)
            || !reply["removed"].is_boolean()
            || (change.action == Action::Remove && reply["removed"] != true)
        {
            return Err("Attachment update was not confirmed.".into());
        }
        Ok(reply)
    }
}
