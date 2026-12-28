//! Global settings, computer tools and workspace actions share the scrolling
//! directory. The account remains pinned below it, including in a team.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::settings_sidebar_model::{Item, Page, foot, groups};
use crate::{
    localization::t as tr,
    theme::{self, Theme, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Icon, MenuItem, PersonMark, PopoverMenu, RowVariant, SidebarRow, SurfaceCorners,
            SurfaceStyledExt,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Selectable as _, v_flex},
    component::Sizable as _,
};
use po_client::cloud_access::organizations::{
    OrganizationMembership, PlanKey, mark_initial, mark_tone,
};

/// The reader's role and the space's plan, as the switcher's menu says them.
fn role_and_plan(space: &OrganizationMembership) -> String {
    let plan = tr(&format!(
        "native.plan.name.{}",
        PlanKey::of(space.plan_id.as_deref().unwrap_or("free")).key()
    ))
    .to_owned();
    match space.role.as_deref() {
        Some(role) => {
            let key = format!("native.space.role.{role}");
            match tr(&key) {
                text if text == key => plan,
                text => format!("{text} · {plan}"),
            }
        }
        None => plan,
    }
}

/// The ADE View's palette, whichever view the window shows: Settings looks
/// the same from either.
pub(in crate::features::settings) fn ade_palette(cx: &App) -> Theme {
    let t = cx.palette();
    if t.agent_stage {
        t
    } else {
        t.with_agent_stage(true)
    }
}

impl SettingsWorkspaceSurface {
    pub(in crate::features::settings) fn sidebar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let t = ade_palette(cx);
        let left = theme::scale().agent_metrics().left;
        let visibility = self.visibility(cx);
        let foot = foot(visibility);
        let space = self.settings_organization(cx).filter(|_| foot.switcher);
        let entry = |page| foot.items.iter().find(|item| item.page == page).copied();
        let account = entry(Page::Account).map(|item| self.nav_row(item, t, cx));
        let scope = space
            .as_ref()
            .map(|space| self.scope_switcher(space, entry(Page::SpaceSettings), cx));
        let heading = |key: &'static str, first: bool| {
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .when(!first, |d| d.mt(px(10.)))
                .px(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                .text_size(px(theme::ty().ui.meta))
                .line_height(px(left.line_height))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.subtle)
                .child(tr(key))
        };
        let directory = v_flex()
            .id("settings-navigation")
            .flex_1()
            .min_h_0()
            .px(px(10.))
            .pb(px(8.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .children(
                groups(visibility)
                    .into_iter()
                    .enumerate()
                    .map(|(index, group)| {
                        v_flex()
                            .flex_shrink_0()
                            .when(index > 0 && group.key.is_none(), |d| {
                                d.child(
                                    div()
                                        .debug_selector(|| "settings-nav-divider".into())
                                        .mx(px(8.))
                                        .my(px(7.))
                                        .h(px(1.))
                                        .bg(t.divider),
                                )
                            })
                            .children(group.key.map(|key| heading(key, index == 0)))
                            .children(
                                group
                                    .items
                                    .into_iter()
                                    .map(|item| self.nav_row(item, t, cx)),
                            )
                    }),
            )
            .when(scope.is_some() || entry(Page::Plan).is_some(), |d| {
                d.child(
                    v_flex()
                        .flex_shrink_0()
                        .mt(px(18.))
                        .children(scope)
                        .children(
                            [Page::Plan, Page::Space]
                                .into_iter()
                                .filter_map(entry)
                                .map(|item| self.nav_row(item, t, cx)),
                        ),
                )
            })
            .child(crate::ui::scrollbar::vertical(
                "settings-navigation-scrollbar",
                &self.sidebar_scroll,
            ));
        v_flex()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar)
            .surface_corners(metric::TASK_DIALOG_RADIUS, SurfaceCorners::left())
            .border_r_1()
            .border_color(t.divider)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(56.))
                    .flex_shrink_0()
                    .px(px(18.))
                    .pt(px(2.))
                    .gap(px(8.))
                    .child(
                        img(SharedString::from(if t.dark {
                            "brand/puppy-dark.svg"
                        } else {
                            "brand/puppy-lite.svg"
                        }))
                        .size(px(22.))
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Contain),
                    )
                    .text_size(px(theme::ty().ui.body + 1.))
                    .line_height(px(left.line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(tr("puppytwo.brand.name"))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().ui.meta))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.subtle)
                            .child(tr("shell.navigation.settings")),
                    ),
            )
            .child(directory)
            .when_some(account, |d, row| {
                d.child(v_flex().flex_shrink_0().px(px(10.)).pb(px(10.)).child(row))
            })
    }

    /// One directory row, in the ADE View's palette and sidebar type.
    fn nav_row(&self, item: Item, t: Theme, cx: &mut Context<Self>) -> SidebarRow {
        let left = theme::scale().agent_metrics().left;
        let selected = self.page == item.page
            || (self.page == Page::CloudComputer && item.page == Page::OtherComputers);
        let email = (item.page == Page::Account)
            .then(|| {
                crate::features::cloud::account::snapshot(cx)?
                    .account
                    .map(|a| a.email)
            })
            .flatten()
            .filter(|e| !e.is_empty());
        let plan = (item.page == Page::Plan)
            .then(|| {
                self.settings_organization(cx)?.plan_id.map(|id| {
                    tr(&format!("native.plan.name.{}", PlanKey::of(&id).key())).to_owned()
                })
            })
            .flatten();
        let row = SidebarRow::new(item.key)
            .debug_selector(move || format!("settings-nav-{:?}", item.page))
            .palette(t)
            .variant(RowVariant::Nav)
            .label(tr(item.key))
            .selected(selected)
            .h(px(32.))
            .when(selected, |r| r.bg(t.selected))
            .px(px(8.))
            .gap(px(8.))
            .rounded(px(6.))
            .text_size(px(theme::ty().ui.body))
            .line_height(px(left.line_height))
            .text_color(if selected { t.text } else { t.sidebar_text })
            .children(plan.map(|label| {
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(t.subtle)
                    .child(label)
            }))
            .on_click(cx.listener(move |s, _, _, cx| s.select_page(item.page, cx)));
        if let Some(email) = email {
            row.leading(PersonMark::new(mark_tone(&email) as usize, mark_initial(&email)).side(18.))
        } else {
            row.icon(Icon::new(item.icon).with_size(px(16.)).color(if selected {
                t.text
            } else {
                t.muted
            }))
        }
    }

    fn scope_switcher(
        &self,
        current: &OrganizationMembership,
        management: Option<Item>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = ade_palette(cx);
        let left = theme::scale().agent_metrics().left;
        let page = self.page;
        let memberships = crate::features::cloud::current_memberships(cx);
        let authority = memberships.and_then(|m| m.authority()).map(str::to_owned);
        let spaces = memberships
            .map(|m| m.organizations().to_vec())
            .unwrap_or_default();
        let entity = cx.entity();
        let current_id = current.id.clone();
        let trigger = SidebarRow::new("settings-scope")
            .debug_selector(|| "settings-scope".into())
            .palette(t)
            .variant(RowVariant::Nav)
            .label(crate::features::cloud::machine_name(current))
            .selected(page == Page::SpaceSettings)
            .h(px(28.))
            .px(px(8.))
            .text_size(px(theme::ty().ui.meta))
            .text_color(t.subtle)
            .line_height(px(left.line_height))
            .child(
                Icon::new("chevrons-up-down")
                    .with_size(px(14.))
                    .color(t.subtle),
            );
        PopoverMenu::new("settings-scope-menu")
            .w_full()
            .anchor(Anchor::TopLeft)
            .offset(px(4.))
            .trigger(trigger)
            .menu(move |menu, _, cx| {
                let t = cx.palette();
                let section = |label: &str| {
                    div()
                        .px(px(8.))
                        .pt(px(6.))
                        .pb(px(2.))
                        .text_size(px(theme::ty().ui.meta))
                        .line_height(px(theme::ty().ui.meta * 1.5))
                        .text_color(t.subtle)
                        .child(label.to_owned())
                };
                let option = |space: &OrganizationMembership| {
                    let id = space.id.clone();
                    let entity = entity.clone();
                    let chosen = space.id == current_id;
                    let authority = authority.clone();
                    let mut item = MenuItem::new(crate::features::cloud::machine_name(space))
                        .icon_element(
                            crate::features::cloud::machine_mark(space).into_any_element(),
                        )
                        .detail_below(role_and_plan(space))
                        .on_click(move |_, cx| {
                            if crate::features::cloud::current_memberships(cx)
                                .and_then(|m| m.authority())
                                == authority.as_deref()
                            {
                                entity.update(cx, |s, cx| s.switch_scope(id.clone(), cx));
                            }
                        });
                    if chosen {
                        item = item
                            .selected(true)
                            .trailing(Icon::new("check").small().stroke(2.).color(t.muted));
                    }
                    item
                };
                let personal: Vec<MenuItem> =
                    spaces.iter().filter(|s| s.is_default).map(option).collect();
                let teams: Vec<MenuItem> = spaces
                    .iter()
                    .filter(|s| !s.is_default)
                    .map(option)
                    .collect();
                let mut menu = menu.w(px(236.)).radius(10.);
                let own: Vec<MenuItem> = management
                    .iter()
                    .map(|item| {
                        let entity = entity.clone();
                        let target = item.page;
                        MenuItem::new(tr(item.key))
                            .id(SharedString::from(format!(
                                "settings-scope-page-{target:?}"
                            )))
                            .selector(format!("settings-scope-page-{target:?}"))
                            .icon(item.icon)
                            .selected(page == target)
                            .on_click(move |_, cx| {
                                entity.update(cx, |s, cx| s.select_page(target, cx))
                            })
                    })
                    .collect();
                if !own.is_empty() {
                    menu = menu.items(own).separator();
                }
                if !personal.is_empty() {
                    menu = menu.items(personal);
                }
                if !teams.is_empty() {
                    menu = menu
                        .child_element(section(tr("native.space.teamSpaces")))
                        .items(teams);
                }
                let entity = entity.clone();
                menu.separator().item(
                    MenuItem::new(tr("native.organization.create"))
                        .icon_sized(Icon::new("plus").with_size(px(15.)).stroke(2.))
                        .on_click(move |_, cx| {
                            entity.update(cx, |_, cx| cx.emit(SettingsEvent::CreateSpace))
                        }),
                )
            })
            .into_any_element()
    }
}
