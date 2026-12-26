use super::*;

impl ServerService {
    pub(super) fn device_exec_available(&self) -> bool {
        self.modules.execute.is_some()
            && self.personal_device_available()
            && crate::platform::process::unprivileged_user()
    }

    pub(super) fn set_device_exec(&self, enabled: bool) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let grant = if enabled {
            if !self.device_exec_available() || self.sharing().paused {
                return Err(SHARING_UNAVAILABLE.into());
            }
            let (_, session) = self.session(&services)?;
            let owner = services
                .presence
                .lock()
                .unwrap()
                .clone()
                .filter(|o| o.account_id == session.user_id)
                .ok_or("Sign in on this computer first.")?;
            if self.sharing().active.as_ref().is_some_and(|o| o != &owner) {
                return Err(SHARING_UNAVAILABLE.into());
            }
            Some((owner, uuid::Uuid::new_v4().to_string()))
        } else {
            None
        };
        self.save(|s| {
            if let Some((owner, _)) = &grant {
                s.active = Some(owner.clone());
            }
            s.device_exec = grant.clone();
        })?;
        let ssh = services.ssh.lock().unwrap().clone();
        if let Some(ssh) = ssh {
            ssh.set_device_grant(grant.and_then(|(o, id)| {
                (o.device_id == ssh.identity.device && o.account_id == ssh.identity.account)
                    .then_some(id)
            }));
        } else if enabled {
            // Upgrade an announcement-only socket without requiring a shared folder.
            services.connector.stop();
            self.connect_active(&services);
        }
        self.emit("status", self.status_value(false));
        Ok(self.status())
    }
}
