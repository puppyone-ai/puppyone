//! A new Cloud computer is one project in one explicitly admitted organization.
//! Keep the operation id on retries. Never replay invitations as part of listing.
use super::projects::{default_destination, destination};
use crate::application::account::organizations_store::{CreationScope, OrganizationStore};
use crate::{
    application::computers::identity::{ComputerIdentity, ComputerShape},
    cloud_access::{
        computers::sandbox::SandboxSettings,
        organizations::MemberRole,
        projects::{self, Project, ProjectUpdate},
        services::{self, Client, Error},
    },
};

/// The values bound to a manual creation attempt. A directory refresh must
/// not change the appearance on a retry of the same request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationIntent {
    pub organization_id: Option<String>,
    pub name: String,
    pub shape: String,
    pub color: String,
    pub operation: String,
}

impl CreationIntent {
    pub fn prepare(
        previous: Option<&Self>,
        organization_id: Option<&str>,
        name: &str,
        shape: &str,
        color: &str,
    ) -> Self {
        let name = name.trim();
        if let Some(previous) = previous
            && previous.organization_id.as_deref() == organization_id
            && previous.name == name
            && previous.shape == shape
            && previous.color == color
            && previous.valid_operation()
        {
            return previous.clone();
        }
        Self {
            organization_id: organization_id.map(str::to_owned),
            name: name.to_owned(),
            shape: shape.to_owned(),
            color: color.to_owned(),
            operation: uuid::Uuid::new_v4().to_string(),
        }
    }

    pub fn valid_operation(&self) -> bool {
        uuid::Uuid::parse_str(&self.operation).is_ok_and(|id| {
            id.get_version_num() == 4
                && id.get_variant() == uuid::Variant::RFC4122
                && id.to_string() == self.operation
        })
    }
}

/// The Cloud decides entitlement. A generic forbidden response never tells
/// the Client that the organization's plan has reached a computer limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreationProblem {
    ProjectLimitReached,
    PermissionDenied,
    SignInRequired,
    Unavailable,
    ScopeChanged,
    OutcomeUnknown,
    Other,
}

impl From<&Error> for CreationProblem {
    fn from(error: &Error) -> Self {
        match (error, error.status_code()) {
            (Error::ProjectLimitReached, _) => Self::ProjectLimitReached,
            (Error::Invalid("membership"), _) => Self::ScopeChanged,
            (Error::Unknown, _) => Self::OutcomeUnknown,
            (_, Some(401)) => Self::SignInRequired,
            (_, Some(403)) => Self::PermissionDenied,
            (Error::Unavailable, _) | (_, Some(408 | 429 | 500..=599)) => Self::Unavailable,
            _ => Self::Other,
        }
    }
}

impl CreationProblem {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::SignInRequired => "cloud.auth.signInRequired",
            Self::ProjectLimitReached => "cloud.catalog.projectLimitReached",
            Self::PermissionDenied => "cloud.initialize.permissionDenied",
            Self::ScopeChanged => "ade.newMachine.noSpaceAvailable",
            Self::Unavailable => "cloud.message.connection-unreachable",
            Self::OutcomeUnknown => "native.auth.error.outcomeUnknown",
            Self::Other => "cloud.catalog.createFailed",
        }
    }
}

pub enum Destination<'a> {
    Selected(&'a str),
    Default,
}

pub enum SetupError {
    Project(Error),
    Computer,
}

/// Native intent without any UI state. The transport is already bound to the
/// login which reviewed this destination.
pub struct CreateProject {
    client: Client,
    scope: CreationScope,
    organization: String,
    name: String,
    operation: String,
    pub(super) appearance: Option<ComputerIdentity>,
}

impl CreateProject {
    pub fn prepare(
        client: Client,
        store: &OrganizationStore,
        requested: Destination<'_>,
        name: &str,
        operation: &str,
        appearance: Option<ComputerIdentity>,
    ) -> Option<Self> {
        let memberships = store.organizations();
        let org = match requested {
            Destination::Selected(id) => destination(memberships, Some(id)),
            Destination::Default => default_destination(memberships),
        }?;
        Some(Self {
            client,
            scope: store.creation_scope(&org.id)?,
            organization: org.id.clone(),
            name: name.trim().to_owned(),
            operation: operation.to_owned(),
            appearance,
        })
    }

    pub fn scope(&self) -> CreationScope {
        self.scope.clone()
    }

    pub fn organization(&self) -> &str {
        &self.organization
    }

    pub fn run(&self) -> services::Result<Project> {
        if self.operation.trim().is_empty() {
            return Err(Error::Invalid("operation"));
        }
        self.scope.check()?;
        self.client.create_project_with_appearance(
            &self.name,
            &self.organization,
            &self.operation,
            self.appearance
                .as_ref()
                .map(ComputerIdentity::to_cloud_appearance)
                .as_ref(),
        )
    }

    pub fn setup(&self, desktop: bool) -> Result<Project, SetupError> {
        let project = self.run().map_err(SetupError::Project)?;
        self.scope.check().map_err(SetupError::Project)?;
        if desktop {
            let settings = SandboxSettings {
                desktop: Some(true),
                ..Default::default()
            };
            self.client
                .update_project_sandbox(&project.id, &settings)
                .map_err(|_| SetupError::Computer)?;
        }
        Ok(project)
    }

    /// Complete the privacy step even if the sheet is dismissed while the
    /// create request is in flight. The API may replay an earlier operation.
    pub fn create_private(self) -> services::Result<PrivateProject> {
        let project = self.run()?;
        if project.visibility.as_deref() != Some("private") {
            let updated = self.client.update_project(
                &project.id,
                ProjectUpdate {
                    visibility: Some("private"),
                    ..Default::default()
                },
            )?;
            if updated.visibility.as_deref() != Some("private") {
                return Err(Error::Invalid("visibility"));
            }
        }
        self.scope.check()?;
        Ok(PrivateProject {
            scope: self.scope,
            client: self.client,
            organization: self.organization,
            project: project.id,
        })
    }
}

/// Only the result of a confirmed privacy change can issue invitations.
/// Both destinations are tied to the original intent.
pub struct PrivateProject {
    scope: CreationScope,
    client: Client,
    organization: String,
    project: String,
}

impl PrivateProject {
    pub fn id(&self) -> &str {
        &self.project
    }

    pub fn invite_selected(self, user_ids: &[String], emails: &[String]) -> services::Result<bool> {
        let mut needs_seat = false;
        for uid in user_ids {
            self.scope.check()?;
            match self.client.add_project_member(&self.project, uid, "editor") {
                Err(error) if error.seat_purchase_required() => needs_seat = true,
                result => {
                    result?;
                }
            }
        }
        for email in emails {
            self.scope.check()?;
            match self
                .client
                .invite(&self.organization, email, MemberRole::Member)
            {
                Err(error) if error.seat_purchase_required() => needs_seat = true,
                result => {
                    result?;
                }
            }
        }
        self.scope.check()?;
        Ok(needs_seat)
    }
}

pub fn named_appearance(shape: &str, color: &str, operation: &str) -> ComputerIdentity {
    ComputerIdentity {
        name: None,
        shape: ComputerShape::parse_id(shape).unwrap_or_default(),
        color: projects::parse_hex_color(color)
            .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(operation).color),
        banner_color: None,
        banner: None,
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_client/application/computers/cloud/creation.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/cloud/creation.rs"]
mod unit_tests;
