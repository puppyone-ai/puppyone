//! Access installations belong to one sign-in, separate from the computer
//! directory. A mobile confirmation never contains a caller-supplied id.
use crate::cloud_access::{
    account::{Broker, Error, model::Binding},
    devices::clients::{self, AccessClient},
};
use std::sync::{Arc, Weak};

pub struct Installations {
    broker: Arc<Broker>,
    login: Binding,
}

pub struct Installation {
    owner: Weak<Broker>,
    row: AccessClient,
}

impl Installations {
    /// Capture before submitting a blocking job. A worker cannot adopt a
    /// replacement login, even if it belongs to the same person.
    pub fn capture(broker: &Arc<Broker>) -> Result<Self, Error> {
        let login = broker.signed_in_binding().ok_or(Error::SessionChanged)?;
        Ok(Self {
            broker: broker.clone(),
            login,
        })
    }

    pub fn read(self) -> Result<Vec<Installation>, Error> {
        let owner = Arc::downgrade(&self.broker);
        Ok(clients::list(&self.broker, &self.login)?
            .into_iter()
            .map(|row| Installation {
                owner: owner.clone(),
                row,
            })
            .collect())
    }
}

impl Installation {
    pub fn registration(&self) -> String {
        self.row.id.to_string()
    }
    pub fn name(&self) -> &str {
        &self.row.name
    }
    pub fn platform(&self) -> &str {
        &self.row.platform
    }
    pub fn is_current(&self) -> bool {
        self.row.current
    }

    pub fn revoke(&self) -> Result<(), Error> {
        let broker = self.owner.upgrade().ok_or(Error::SessionChanged)?;
        if self.is_current() {
            return Err(Error::SessionChanged);
        }
        self.row.revoke(&broker)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/application/account/installations.rs"]
mod integration_tests;
