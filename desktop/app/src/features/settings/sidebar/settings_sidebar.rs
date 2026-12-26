//! Settings' sidebar, drawn as the ADE View's sidebar in either view: its
//! fill, its 13px rows and quiet headings without dividers, "Settings" over
//! the directory. The foot is the space Settings manages, as the ADE
//! sidebar's foot is the account: one of the sidebar's own rows (a person's
//! circle for Personal, a rounded square for a team space) with a quiet
//! chevron. Its menu opens on the space's own pages (Account and Plan, or
//! Members, Plan and its settings), then lists Personal, the team spaces with
//! the reader's role and plan, and creating one.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::settings_sidebar_model::{Item, foot, groups};
use crate::{
    localization::t as tr,
    theme::{self, Theme, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Icon, MenuItem, PopoverMenu, RowVariant, SidebarRow, SurfaceCorners, SurfaceStyledExt,
        },
    },
};
use po_client::cloud_access::organizations::{OrganizationMembership, PlanKey};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Selectable as _, v_flex},
    component::Sizable as _,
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
        let menu_width = width - metric::SIDEBAR_ROW_LEFT_GAP - metric::SIDEBAR_ROW_RIGHT_GAP;
        let heading = |key: &'static str, first: bool| {
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .when(!first, |d| d.mt(px(10.)))
                .px(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
                .text_size(px(left.meta))
                .line_height(px(left.line_height))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.subtle)
                .child(tr(key))
        };
        let directory = v_flex()
            .id("settings-navigation")
            .flex_1()
            .min_h_0()
            .px(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .pb(px(8.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .children(
                groups(visibility)
                    .into_iter()
                    .enumerate()
                    .map(|(index, group)| {
                        v_flex()
                            .children(group.key.map(|key| heading(key, index == 0)))
                            .children(
                                group
                                    .items
                                    .into_iter()
                                    .map(|item| self.nav_row(item, t, cx)),
                            )
                    }),
            )
            .child(crate::ui::scrollbar::vertical(
                "settings-navigation-scrollbar",
                &self.sidebar_scroll,
            ));
        let space = self.settings_organization(cx).filter(|_| foot.switcher);
        let foot_rows: Vec<AnyElement> = match space {
            Some(space) => vec![self.scope_switcher(&space, foot.items, menu_width, cx)],
            None => foot
                .items
                .into_iter()
                .map(|item| self.nav_row(item, t, cx).into_any_element())
                .collect(),
        };
        v_flex()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar)
            .surface_corners(metric::TASK_DIALOG_RADIUS, SurfaceCorners::left())
            .border_r_1()
            .border_color(t.sidebar_divider)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(52.))
                    .flex_shrink_0()
                    .px(px(
                        metric::SIDEBAR_ROW_LEFT_GAP + metric::SIDEBAR_ROW_CONTENT_LEFT
                    ))
                    .gap(px(7.))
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
                    .text_size(px(left.content + 2.))
                    .line_height(px(left.line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(tr("puppytwo.brand.name"))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(left.meta))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.subtle)
                            .child(tr("shell.navigation.settings")),
                    ),
            )
            .child(directory)
            .when(!foot_rows.is_empty(), |d| {
                d.child(
                    v_flex()
                        .flex_shrink_0()
                        .px(px(metric::SIDEBAR_ROW_LEFT_GAP))
                        .py(px(6.))
                        .children(foot_rows),
                )
            })
    }

    /// One directory row, in the ADE View's palette and sidebar type.
    fn nav_row(&self, item: Item, t: Theme, cx: &mut Context<Self>) -> SidebarRow {
        let left = theme::scale().agent_metrics().left;
        SidebarRow::new(item.key)
            .debug_selector(move || format!("settings-nav-{:?}", item.page))
            .palette(t)
            .variant(RowVariant::Nav)
            .icon(item.icon)
            .label(tr(item.key))
            .selected(self.page == item.page)
            .text_size(px(left.content))
            .line_height(px(left.line_height))
            .on_click(cx.listener(move |s, _, _, cx| s.select_page(item.page, cx)))
    }

    /// The scope switcher: a row like the ones above it, and its menu, which
    /// opens on the space's own `pages`.
    fn scope_switcher(
        &self,
        current: &OrganizationMembership,
        pages: Vec<Item>,
        menu_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = ade_palette(cx);
        let left = theme::scale().agent_metrics().left;
        let on_page = pages.iter().any(|item| item.page == self.page);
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
            .leading(crate::features::cloud::machine_mark(current).into_any_element())
            .label(crate::features::cloud::machine_name(current))
            .selected(on_page)
            .text_size(px(left.content))
            .line_height(px(left.line_height))
            .child(
                Icon::new("chevrons-up-down")
                    .with_size(px(14.))
                    .color(t.subtle),
            );
        PopoverMenu::new("settings-scope-menu")
            .w_full()
            .anchor(Anchor::BottomLeft)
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
                let mut menu = menu.w(px(menu_width.max(200.)));
                let own: Vec<MenuItem> = pages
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
