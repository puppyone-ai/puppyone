use super::*;

impl ServerService {
    pub(super) fn screen_presence(
        &self,
        grant: &Option<crate::workspace::hosts::screen::Grant>,
    ) -> Option<Owner> {
        if !self.modules.agent_runtime && self.screen_available() {
            return grant.as_ref().map(|g| g.owner.clone());
        }
        None
    }

    pub(super) fn screen_available(&self) -> bool {
        self.modules.screen.is_some() && self.personal_device_available()
    }
    pub(super) fn set_screen(&self, mode: &str) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let grant = match mode {
            "off" => None,
            "view" | "control" if self.screen_available() => {
                let services = self.services()?;
                let (_, session) = self.session(&services)?;
                let sharing = self.sharing();
                let owner = services
                    .presence
                    .lock()
                    .unwrap()
                    .clone()
                    .or_else(|| sharing.active.clone())
                    .filter(|o| o.account_id == session.user_id)
                    .ok_or("Sign in on this computer first.")?;
                if sharing.paused || sharing.active.as_ref().is_some_and(|other| other != &owner) {
                    return Err(SHARING_UNAVAILABLE.into());
                }
                Some(crate::workspace::hosts::screen::Grant {
                    owner,
                    control: mode == "control",
                    revision: uuid::Uuid::new_v4().to_string(),
                })
            }
            _ => return Err(SHARING_UNAVAILABLE.into()),
        };
        self.save(|s| s.screen = grant)?;
        self.emit("status", self.status_value(false));
        Ok(self.status())
    }
    pub(super) fn screen_mode(
        &self,
        sharing: &Sharing,
        registered: Option<&Owner>,
    ) -> Option<&'static str> {
        self.screen_available().then(|| {
            let fallback = self.screen_presence(&sharing.screen);
            let owner = registered.or(sharing.active.as_ref()).or(fallback.as_ref());
            match sharing
                .screen
                .as_ref()
                .filter(|grant| Some(&grant.owner) == owner)
            {
                Some(grant) if grant.control => "control",
                Some(_) => "view",
                None => "off",
            }
        })
    }
}
