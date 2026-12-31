//! Organization membership, roles and billing destinations.
//! Kept in this module for the legacy cache format. Only catalog entries
//! identify routable cloud computers. An organization never supplies a route.
use super::catalog::Item;
use super::livery::{LiveryFamily, LiverySpec, normalize_seed, resolve_machine_livery};
use super::services::{Client, Error, Result, decode, segment, unwrap};
use crate::text::locale_compare;
use http::Method;
use serde::Deserialize;
use serde_json::json;

/// `DesktopCloudOrganization`: a space. `is_default`, `role`,
/// `can_manage_space`, `can_create_projects` and `billing_plan_id` are
/// absent on older deployments; the account's own space is never inferred
/// from a name.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Organization {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_default: Option<bool>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub can_manage_space: Option<bool>,
    #[serde(default)]
    pub can_create_projects: Option<bool>,
    /// Operating systems a new computer here can run; older deployments
    /// send none and run Linux only.
    #[serde(default)]
    pub computer_platforms: Vec<String>,
    /// The plan billing published for this space.
    #[serde(default)]
    pub billing_plan_id: Option<String>,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub seat_limit: u64,
    #[serde(default)]
    pub livery_family: Option<String>,
    #[serde(default)]
    pub livery_seed: Option<u32>,
}

/// `CreateTeamDialog`'s and `SpaceSettings`' name limit.
pub const SPACE_NAME_MAX: usize = 80;
/// `DesktopCloudOrgMember`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Member {
    pub user_id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// `owner`, `member`, `viewer` or a role this client does not know.
    pub role: String,
}
impl Member {
    /// `display_name || email || user_id`.
    pub fn label(&self) -> &str {
        [self.display_name.as_deref(), self.email.as_deref()]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or(&self.user_id)
    }
}
/// The two roles an owner gives: a paid seat or a free viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberRole {
    #[default]
    Viewer,
    Member,
}
impl MemberRole {
    pub fn key(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Member => "member",
        }
    }
}

impl Client {
    /// `createCloudTeam`: a new space named `name`, starting on Free.
    pub(crate) fn create_space(&self, name: &str) -> Result<Organization> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > SPACE_NAME_MAX {
            return Err(Error::Invalid("name"));
        }
        decode(
            self.send(
                Method::POST,
                "/organizations/".into(),
                Some(json!({ "name": name })),
                None,
            )?,
            "space",
        )
    }
    /// `updateCloudSpace`: the space's name, by its owner.
    pub(crate) fn rename_space(&self, org: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > SPACE_NAME_MAX {
            return Err(Error::Invalid("name"));
        }
        let path = format!("/organizations/{}", segment(org)?);
        self.send(Method::PUT, path, Some(json!({ "name": name })), None)
            .map(|_| ())
    }
    /// `updateCloudSpaceLivery`: update a space's livery family and seed.
    pub fn update_space_livery(
        &self,
        org: &str,
        family: super::livery::LiveryFamily,
        seed: u32,
    ) -> Result<()> {
        let path = format!("/organizations/{}", segment(org)?);
        let safe_seed = seed % super::livery::LIVERY_SEED_MODULO;
        self.send(
            Method::PUT,
            path,
            Some(json!({
                "livery_family": family.key(),
                "livery_seed": safe_seed,
            })),
            None,
        )
        .map(|_| ())
    }
    /// `listCloudOrganizationMembers`.
    pub(crate) fn members(&self, org: &str) -> Result<Vec<Member>> {
        decode(
            self.send(
                Method::GET,
                format!("/organizations/{}/members", segment(org)?),
                None,
                None,
            )?,
            "members",
        )
    }
    /// `inviteCloudSpaceMember`: the invitation link, when the server made one.
    pub(crate) fn invite(
        &self,
        org: &str,
        email: &str,
        role: MemberRole,
    ) -> Result<Option<String>> {
        let email = email.trim();
        if email.is_empty() {
            return Err(Error::Invalid("email"));
        }
        let path = format!("/organizations/{}/invite", segment(org)?);
        let value = unwrap(self.send(
            Method::POST,
            path,
            Some(json!({ "email": email, "role": role.key() })),
            None,
        )?);
        Ok(value["invite_url"].as_str().map(str::to_owned))
    }
    /// `updateCloudSpaceMemberRole`.
    pub(crate) fn set_member_role(&self, org: &str, user: &str, role: MemberRole) -> Result<()> {
        let path = format!(
            "/organizations/{}/members/{}/role",
            segment(org)?,
            segment(user)?
        );
        self.send(Method::PUT, path, Some(json!({ "role": role.key() })), None)
            .map(|_| ())
    }
    /// `removeCloudSpaceMember`.
    pub(crate) fn remove_member(&self, org: &str, user: &str) -> Result<()> {
        let path = format!(
            "/organizations/{}/members/{}",
            segment(org)?,
            segment(user)?
        );
        self.send(Method::DELETE, path, None, None).map(|_| ())
    }
    /// `transferCloudSpaceOwnership`.
    pub(crate) fn transfer_ownership(&self, org: &str, user: &str) -> Result<()> {
        let path = format!("/organizations/{}/ownership/transfer", segment(org)?);
        self.send(
            Method::POST,
            path,
            Some(json!({ "user_id": segment(user)? })),
            None,
        )
        .map(|_| ())
    }
    /// `listCloudOrganizations`: the spaces this account belongs to.
    pub fn organizations(&self) -> Result<Vec<Organization>> {
        decode(
            self.send(Method::GET, "/organizations/".into(), None, None)?,
            "organizations",
        )
    }
    /// `ensurePersonalCloudSpace`: deliberate provisioning of this account's
    /// own space; the server returns the same one on every call. Only a
    /// deployment without the route (404) is asked the older way, and its
    /// answer is the default space; authentication and network failures are
    /// never retried.
    pub fn ensure_default_space(&self) -> Result<Organization> {
        match self.send(Method::POST, "/auth/default-space".into(), None, None) {
            Ok(value) => decode(value, "default space"),
            Err(Error::Status(404)) => {
                let space: Organization = decode(
                    self.send(Method::POST, "/auth/personal-space".into(), None, None)?,
                    "default space",
                )?;
                Ok(Organization {
                    is_default: Some(true),
                    ..space
                })
            }
            Err(error) => Err(error),
        }
    }
}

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
    let mut memberships = organizations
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
    memberships.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| locale_compare(&a.name, &b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(memberships)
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
pub fn project_organization<'a>(
    memberships: &'a [OrganizationMembership],
    project: Option<&str>,
    items: &[Item],
) -> Option<&'a OrganizationMembership> {
    let project = project?;
    let owner = items
        .iter()
        .find(|item| item.cloud_project.as_deref() == Some(project))?
        .cloud_organization
        .as_deref()?;
    memberships.iter().find(|machine| machine.id == owner)
}

/// Resolve Settings in the requested or open computer's organization.
/// Only an unscoped request may use the default membership.
pub fn settings_organization<'a>(
    signed_in: bool,
    memberships: &'a [OrganizationMembership],
    owner: Option<&str>,
    requested: Option<&str>,
) -> Option<&'a OrganizationMembership> {
    if !signed_in {
        return None;
    }
    let find =
        |id: Option<&str>| id.and_then(|id| memberships.iter().find(|machine| machine.id == id));
    if requested.is_some() || owner.is_some() {
        return find(requested.or(owner));
    }
    memberships.iter().find(|membership| membership.is_default)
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
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/organizations/mod.rs"]
mod unit_tests;
