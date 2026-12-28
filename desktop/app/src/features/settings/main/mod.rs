//! Port of `settings/main/*` and the `SettingsView.tsx` page switch.
mod account_settings_view;
mod appearance_settings_view;
pub(super) use appearance_settings_view::AppearancePicker;
mod choice_card;
mod cloud_computer_settings_view;
mod create_new_settings_view;
mod experimental_settings_view;
mod file_settings_views;
mod general_settings_view;
mod local_project_settings_view;
mod machine_livery_view;
mod machine_settings_view;
mod other_app_imports_settings_view;
mod other_computers_settings_view;
pub(super) use other_computers_settings_view::{AccessDialog, AccessPage, CloudDetails};
pub(crate) mod plan;
mod privacy_settings_view;
mod repository_settings_views;
mod style_settings_view;
mod template_settings_view;
mod typography_settings_view;
mod workspace_view_settings_view;
pub(super) use cloud_computer_settings_view::ComputerPage;
pub(super) use create_new_settings_view::CreateNewMenu;
pub(super) use machine_settings_view::SpacePage;
pub(super) use plan::PlanPage;

use super::{
    settings_workspace_surface::SettingsWorkspaceSurface, sidebar::settings_sidebar_model::Page,
};
use crate::{
    localization::t as tr,
    ui::{appearance::ActiveAppearance, components::SettingsSection},
};
use gpui::{prelude::*, *};
impl SettingsWorkspaceSurface {
    pub(in crate::features::settings) fn page_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        match self.page {
            Page::General => self.general(t, cx),
            Page::Appearance => self.appearance(t, cx),
            Page::Typography => self.typography(t, cx),
            Page::CreateNew => self.create_new(t, cx),
            Page::OtherAppImports => self.other_app_imports(t, cx),
            Page::Integrations => self.integrations(cx),
            Page::Privacy => self.privacy(t, cx),
            Page::OtherComputers => self.other_computers(t, cx),
            Page::Experimental => self.experimental(cx),
            Page::LocalAgents => SettingsSection::new(tr(Page::LocalAgents.title()))
                .child(self.agents.clone())
                .into_any_element(),
            Page::ModelConnections => {
                // The connection flow owns its own title (list/detail/edit).
                div().w_full().child(self.models.clone()).into_any_element()
            }
            Page::CloudComputer => self.cloud_computer(t, cx),
            Page::Project => self.local_project(t, window, cx),
            Page::CloudHosting => self.cloud_hosting(t, cx),
            Page::Git => self.git(t, cx),
            Page::Files => self.files(t, cx),
            Page::Account => self.account(t, cx),
            Page::Space => self.members(t, cx),
            Page::SpaceSettings => self.space_details(t, cx),
            Page::Plan => self.plan(t, cx),
        }
    }
}
