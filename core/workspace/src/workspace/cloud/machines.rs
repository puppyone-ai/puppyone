//! Cloud Machines (`Personal Machine` and `Team Machine`, backed by Cloud
//! organizations): the hosted Cloud computers an account's projects and
//! sessions live on. An account is a person; a Cloud Machine is ownership: the
//! account's own (default) Personal Machine beside any number of shared Team
//! Machines. The server states which machine is the account's default and
//! whether this account may create projects in each; an old server that does
//! not say the latter is unavailable for grouping, never guessed from a name or
//! a member count.
use super::catalog::Item;
use super::livery::{LiveryFamily, LiverySpec, normalize_seed, resolve_machine_livery};
use super::services::{Client, Error, Organization, Result};
use crate::text::locale_compare;
use crate::workspace::machine::{ConnectionTarget, MachineKind};

/// A hosted Cloud Machine (`Personal Machine` or `<Team> Machine`), backed by
/// a Cloud organization.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudMachine {
    pub id: String,
    pub name: String,
    /// The account's own default Cloud Machine ("Personal Machine").
    pub is_default: bool,
    pub role: Option<String>,
    pub can_manage_space: bool,
    pub can_create_projects: bool,
    /// The billing plan this Cloud Machine is on, when billing has published one.
    pub plan_id: Option<String>,
    /// Explicit livery family chosen by the Machine owner; falls back
    /// deterministically to the Machine's ID when unset.
    pub livery_family: Option<LiveryFamily>,
    /// Explicit livery seed (`0..9999`); falls back deterministically to the
    /// Machine's ID when unset.
    pub livery_seed: Option<u32>,
}

impl CloudMachine {
    /// Unified cross-view [`ConnectionTarget`] for this Cloud Machine.
    pub fn connection_target(&self) -> ConnectionTarget {
        ConnectionTarget::Cloud(self.id.clone())
    }

    pub const fn kind(&self) -> MachineKind {
        if self.is_default {
            MachineKind::PersonalCloud
        } else {
            MachineKind::TeamCloud
        }
    }

    /// Deterministic resolved livery for this Cloud Machine.
    pub fn livery(&self) -> LiverySpec {
        resolve_machine_livery(&self.id, self.livery_family, self.livery_seed)
    }
}

/// `can_create_projects` for every Cloud Machine, or nothing: one machine the
/// server does not describe makes the whole answer unusable. The account's own
/// Personal Machine first, then by name and identity.
pub fn from_organizations(organizations: Vec<Organization>) -> Result<Vec<CloudMachine>> {
    let mut machines = organizations
        .into_iter()
        .map(|org| {
            Ok(CloudMachine {
                can_create_projects: org.can_create_projects.ok_or(Error::Invalid("spaces"))?,
                id: org.id,
                name: org.name,
                is_default: org.is_default == Some(true),
                role: org.role,
                can_manage_space: org.can_manage_space == Some(true),
                plan_id: org.billing_plan_id,
                livery_family: org.livery_family.as_deref().and_then(LiveryFamily::parse),
                livery_seed: normalize_seed(org.livery_seed),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    machines.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| locale_compare(&a.name, &b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(machines)
}

/// Discovers the account's Cloud Machines, provisioning the default Personal
/// Machine once if missing.
pub fn discover(client: &Client) -> Result<Vec<CloudMachine>> {
    let mut organizations = client.organizations()?;
    if !organizations.iter().any(|org| org.is_default == Some(true)) {
        let own = client.ensure_default_space()?;
        organizations.retain(|org| org.id != own.id);
        organizations.push(own);
    }
    from_organizations(organizations)
}

/// The Cloud Machine that holds an open Cloud project, once the account's
/// catalog names it.
pub fn project_machine<'a>(
    machines: &'a [CloudMachine],
    project: Option<&str>,
    items: &[Item],
) -> Option<&'a CloudMachine> {
    let project = project?;
    let owner = items
        .iter()
        .find(|item| item.cloud_project.as_deref() == Some(project))?
        .cloud_organization
        .as_deref()?;
    machines.iter().find(|machine| machine.id == owner)
}

/// The one Cloud Machine Settings manages: the machine its opener named, else
/// the one holding the open Cloud project (`owner`), else the account's own
/// Personal Machine.
pub fn settings_machine<'a>(
    signed_in: bool,
    machines: &'a [CloudMachine],
    owner: Option<&str>,
    requested: Option<&str>,
) -> Option<&'a CloudMachine> {
    if !signed_in {
        return None;
    }
    let find =
        |id: Option<&str>| id.and_then(|id| machines.iter().find(|machine| machine.id == id));
    find(requested)
        .or_else(|| find(owner))
        .or_else(|| machines.iter().find(|machine| machine.is_default))
        .or_else(|| machines.first())
}

/// `SpacePlanKey`: the three plans people choose between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanKey {
    Free,
    Team,
    Enterprise,
}
impl PlanKey {
    /// `spacePlanKey`: the plan a space's projects use, from billing's id.
    pub fn of(plan_id: &str) -> Self {
        match plan_id {
            "plus" | "personal" | "team_v2" => Self::Team,
            "business" | "pro" | "team" | "enterprise_v2" | "enterprise" => Self::Enterprise,
            _ => Self::Free,
        }
    }
    /// The key under `onboarding.spaces.plan.*` and `settings.plan.name.*`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Team => "team",
            Self::Enterprise => "enterprise",
        }
    }
}

/// `spaceDisplayName`: the account's own space reads as `personal`, never
/// the server's generated name, so it cannot be mistaken for a shared space
/// named after the account.
pub fn display_name<'a>(machine: &'a CloudMachine, personal: &'a str) -> &'a str {
    if machine.is_default {
        personal
    } else {
        &machine.name
    }
}

/// `SPACE_MARK_TONES`.
pub const MARK_TONES: u32 = 6;
/// `spaceMarkTone`: one stable tone per space id, so a space looks the same
/// wherever it appears.
pub fn mark_tone(id: &str) -> u32 {
    id.chars()
        .fold(0u32, |hash, c| hash.wrapping_mul(31).wrapping_add(c as u32))
        % MARK_TONES
}
/// `spaceMarkInitial`: the first letter of the space's own name.
pub fn mark_initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map_or_else(|| "S".to_owned(), |c| c.to_uppercase().collect())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/unit/po_workspace/cloud/machines.rs"]
mod unit_tests;
