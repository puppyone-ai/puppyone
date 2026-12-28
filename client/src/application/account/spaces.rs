//! Organization actions. Membership, roster and access must describe the
//! same login and selected organization. Cloud still authorizes every write.
mod plan;

use super::organizations_store::OrganizationStore;
use crate::cloud_access::{
    account::{Broker, model::Binding},
    billing,
    organizations::{Member, MemberRole},
    services::{BrokerTransport, Client, Error, Result},
};
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub struct Space {
    login: Binding,
    broker: Arc<Broker>,
    id: String,
    selected: Weak<()>,
    can_manage: bool,
    people: Client,
    billing: billing::Client,
}

pub enum Change {
    Rename(String),
    Invite(String, MemberRole),
    Role(String, MemberRole),
    Remove(String),
    Transfer(String),
}

#[derive(Clone)]
pub struct Roster {
    space: Space,
    members: Vec<Member>,
    actor: String,
    owner: bool,
}

fn require(ok: bool) -> Result<()> {
    ok.then_some(())
        .ok_or(Error::Invalid("organization access"))
}

fn transport(broker: &Arc<Broker>, login: &Binding) -> Arc<BrokerTransport> {
    Arc::new(BrokerTransport {
        broker: broker.clone(),
        binding: login.clone(),
        cancel: Default::default(),
    })
}

impl Space {
    /// Creating a space is an account action. It does not require prior
    /// membership in another space and must never be replayed on login.
    pub fn create(broker: &Arc<Broker>, login: &Binding, name: &str) -> Result<String> {
        require(broker.signed_in_binding().as_ref() == Some(login))?;
        let created = Client::new(transport(broker, login)).create_space(name)?;
        require(
            !created.id.trim().is_empty() && broker.signed_in_binding().as_ref() == Some(login),
        )?;
        Ok(created.id)
    }

    pub fn selected(
        store: &OrganizationStore,
        broker: Arc<Broker>,
        login: Binding,
        id: &str,
    ) -> Option<Self> {
        if store.authority()? != OrganizationStore::authority_key(&login)
            || broker.signed_in_binding().as_ref() != Some(&login)
        {
            return None;
        }
        let selected = store.active_scope(id)?;
        let org = store.active_organization()?;
        let transport = transport(&broker, &login);
        Some(Self {
            login,
            broker,
            id: id.to_owned(),
            selected,
            can_manage: org.can_manage_space,
            people: Client::new(transport.clone()),
            billing: billing::Client::new(transport),
        })
    }

    pub fn current(&self) -> bool {
        self.selected.upgrade().is_some()
            && self.broker.signed_in_binding().as_ref() == Some(&self.login)
    }

    pub fn members(&self) -> Result<Vec<Member>> {
        require(self.current())?;
        let members = self.people.members(&self.id)?;
        let mut ids = std::collections::HashSet::new();
        require(
            self.current()
                && members
                    .iter()
                    .all(|row| !row.user_id.trim().is_empty() && ids.insert(&row.user_id)),
        )?;
        Ok(members)
    }

    pub fn read(&self) -> Result<Roster> {
        let members = self.members()?;
        let access = self.billing.access(&self.id)?;
        require(self.current())?;
        Ok(Roster {
            space: self.clone(),
            members,
            actor: access.user_id,
            owner: self.can_manage && access.role == "owner",
        })
    }
}

impl Roster {
    pub fn current(&self) -> bool {
        self.space.current()
    }
    pub fn members(&self) -> &[Member] {
        &self.members
    }
    pub fn owner(&self) -> bool {
        self.owner && self.current()
    }

    fn target(&self, user: &str) -> Result<&Member> {
        self.members
            .iter()
            .find(|m| {
                m.user_id == user
                    && m.user_id != self.actor
                    && m.user_id != self.space.login.user
                    && matches!(m.role.as_str(), "viewer" | "member")
            })
            .ok_or(Error::Invalid("member"))
    }

    /// Re-read owner and target immediately before a destructive change.
    /// A new grant after a round trip must not revive an open confirmation.
    pub fn apply(&self, change: Change) -> Result<Option<String>> {
        require(self.owner())?;
        let fresh = self.space.read()?;
        require(fresh.owner() && self.actor == fresh.actor)?;
        if let Change::Role(id, _) | Change::Remove(id) | Change::Transfer(id) = &change {
            require(self.target(id)?.role == fresh.target(id)?.role)?;
        }
        let client = &self.space.people;
        let org = &self.space.id;
        require(self.current())?;
        let invite = match change {
            Change::Rename(name) => client.rename_space(org, &name).map(|_| None)?,
            Change::Invite(email, role) => {
                Some(client.invite(org, &email, role)?.unwrap_or_default())
            }
            Change::Role(id, role) => client.set_member_role(org, &id, role).map(|_| None)?,
            Change::Remove(id) => client.remove_member(org, &id).map(|_| None)?,
            Change::Transfer(id) => client.transfer_ownership(org, &id).map(|_| None)?,
        };
        require(self.current())?;
        Ok(invite)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/application/account/spaces.rs"]
mod integration_tests;
