//! Organization membership, roles and billing destinations.
//! Kept in this module for the legacy cache format. Only catalog entries
//! identify routable cloud computers. An organization never supplies a route.
use super::catalog::Item;
use super::livery::{LiveryFamily, LiverySpec, normalize_seed, resolve_machine_livery};
use super::services::{Client, Error, Organization, Result};
use crate::text::locale_compare;

/// One account's membership in an organization.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrganizationMembership {
    pub id: String,
    pub name: String,
    /// Navigation preference only. It may point to a shared organization.
    pub is_default: bool,
    pub role: Option<String>,
    pub can_manage_space: bool,
    pub can_create_projects: bool,
    /// A new computer here can run Windows instead of Linux.
    pub offers_windows: bool,
    /// The billing plan for this organization, when billing has published one.
    pub plan_id: Option<String>,
    /// Explicit livery family chosen by the organization owner; falls back
    /// deterministically to the organization's ID when unset.
    pub livery_family: Option<LiveryFamily>,
    /// Explicit livery seed (`0..9999`); falls back deterministically to the
    /// organization's ID when unset.
    pub livery_seed: Option<u32>,
}

impl OrganizationMembership {
    /// Default appearance family for the organization's computers.
    pub fn livery(&self) -> LiverySpec {
        resolve_machine_livery(&self.id, self.livery_family, self.livery_seed)
    }
}

/// Keep the account's default organization first. Missing capabilities
/// must not be guessed from membership or a display name.
pub fn from_organizations(organizations: Vec<Organization>) -> Result<Vec<OrganizationMembership>> {
    let mut machines = organizations
        .into_iter()
        .map(|org| {
            Ok(OrganizationMembership {
                can_create_projects: org.can_create_projects.ok_or(Error::Invalid("spaces"))?,
                offers_windows: org.computer_platforms.iter().any(|p| p == "windows"),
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

/// Resolve the account's default organization once, reusing memberships.
pub fn discover(client: &Client) -> Result<Vec<OrganizationMembership>> {
    let mut organizations = client.organizations()?;
    if !organizations.iter().any(|org| org.is_default == Some(true)) {
        let own = client.ensure_default_space()?;
        organizations.retain(|org| org.id != own.id);
        organizations.push(own);
    }
    from_organizations(organizations)
}

/// Resolve the organization of an authorized computer for settings.
pub fn project_machine<'a>(
    machines: &'a [OrganizationMembership],
    project: Option<&str>,
    items: &[Item],
) -> Option<&'a OrganizationMembership> {
    let project = project?;
    let owner = items
        .iter()
        .find(|item| item.cloud_project.as_deref() == Some(project))?
        .cloud_organization
        .as_deref()?;
    machines.iter().find(|machine| machine.id == owner)
}

/// Resolve Settings in the requested or open computer's organization.
/// Only an unscoped request may use the default membership.
pub fn settings_machine<'a>(
    signed_in: bool,
    machines: &'a [OrganizationMembership],
    owner: Option<&str>,
    requested: Option<&str>,
) -> Option<&'a OrganizationMembership> {
    if !signed_in {
        return None;
    }
    let find =
        |id: Option<&str>| id.and_then(|id| machines.iter().find(|machine| machine.id == id));
    if requested.is_some() || owner.is_some() {
        return find(requested.or(owner));
    }
    machines.iter().find(|membership| membership.is_default)
}

/// `SpacePlanKey`: the three plans people choose between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanKey {
    Free,
    Pro,
    Team,
}
impl PlanKey {
    /// `spacePlanKey`: the plan a space's projects use, from billing's id.
    pub fn of(plan_id: &str) -> Self {
        match plan_id {
            "plus" | "personal" | "team_v2" => Self::Pro,
            "business" | "pro" | "team" | "enterprise_v2" | "enterprise" => Self::Team,
            _ => Self::Free,
        }
    }
    /// The key under `native.plan.name.*`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Pro => "pro",
            Self::Team => "team",
        }
    }
}

/// A default organization can be shared. Only use the fallback for an empty name.
pub fn display_name<'a>(org: &'a OrganizationMembership, fallback: &'a str) -> &'a str {
    if org.name.trim().is_empty() {
        fallback
    } else {
        &org.name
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
