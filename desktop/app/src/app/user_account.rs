//! Shared User / Account presentation facade over the process-wide
//! [`crate::features::cloud::account`] kernel.
//!
//! Consumed by BOTH outer workspace shells — IDE View ([`super::chrome`]) and
//! ADE View ([`super::agent_sidebar`]) — so authentication state, avatar marks,
//! sign-in triggers, and the Account menu are decoupled from any single view.
use po_client::cloud_access::{
    account::Status,
    organizations::{mark_initial, mark_tone},
};
use crate::{
    features::{cloud::account as auth, flags},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Menu, MenuItem, MenuVariant, PersonMark},
    },
};
use gpui::{prelude::*, *};

/// Public window-level projection of the process-wide user account kernel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum UserAccountState {
    /// Auth service is disabled, unavailable, or still restoring on launch.
    Unavailable,
    /// Account service is ready and no user is currently signed in.
    SignedOut,
    /// A user is signed in.
    SignedIn { email: String },
}

/// Resolves the current user account state for any view shell.
pub(in crate::app) fn state(cx: &App) -> UserAccountState {
    let available = flags::account_available(cx) && auth::status(cx) != Some(Status::Restoring);
    if !available {
        return UserAccountState::Unavailable;
    }
    match email(cx) {
        Some(email) if !email.is_empty() => UserAccountState::SignedIn { email },
        _ if auth::has_account(cx) => UserAccountState::SignedIn {
            email: String::new(),
        },
        _ => UserAccountState::SignedOut,
    }
}

/// Signed-in account email, if any.
pub(in crate::app) fn email(cx: &App) -> Option<String> {
    auth::snapshot(cx)?.account.map(|account| account.email)
}

/// Whether account controls (Sign in or signed-in menu) should appear.
pub(in crate::app) fn available(cx: &App) -> bool {
    !matches!(state(cx), UserAccountState::Unavailable)
}

/// Whether the user can sign in right now.
pub(in crate::app) fn signs_in(cx: &App) -> bool {
    matches!(state(cx), UserAccountState::SignedOut)
}

/// Consistent person circle mark: one deterministic tone per email, initial glyph.
pub(in crate::app) fn avatar(email: &str, side: f32) -> PersonMark {
    PersonMark::new(mark_tone(email) as usize, mark_initial(email)).side(side)
}

/// Signs out on the shared auth kernel.
pub(in crate::app) fn sign_out(cx: &App) {
    auth::sign_out(cx);
}

/// The IDE header shows these rows directly. The ADE footer opens them from Account.
pub(in crate::app) fn fill_account_menu(
    menu: Menu,
    email: String,
    muted: Rgba,
    billing: Option<gpui::AnyElement>,
    organizations: Vec<MenuItem>,
    on_account: impl Fn(&mut Window, &mut App) + 'static,
    on_settings: impl Fn(&mut Window, &mut App) + 'static,
) -> Menu {
    let menu = menu
        .variant(MenuVariant::Project)
        .item(MenuItem::new(email).fact(true).color(muted))
        .separator();
    let menu = if let Some(billing) = billing {
        menu.child_element(billing).separator()
    } else {
        menu
    };
    let menu = if organizations.is_empty() {
        menu
    } else {
        menu.items(organizations).separator()
    };
    menu.items([
        MenuItem::new(tr("settings.sidebar.account")).on_click(on_account),
        MenuItem::new(tr("shell.navigation.settings")).on_click(on_settings),
    ])
    .separator()
    .item(MenuItem::new(tr("settings.account.signOut")).on_click(|_, cx| sign_out(cx)))
}

/// List memberships, including organizations with no computers or no create
/// permission. A computer's focus never determines the selected membership.
pub(in crate::app) fn organization_items(
    cx: &App,
    include_current: bool,
    on_create: impl Fn(&mut Window, &mut App) + 'static,
) -> Vec<MenuItem> {
    use crate::features::cloud;
    use po_client::cloud_access::organizations::PlanKey;
    let Some(store) = cloud::current_memberships(cx) else {
        return Vec::new();
    };
    let Some(authority) = store.authority() else {
        return Vec::new();
    };
    let active = store.active_organization();
    let mut items = Vec::new();
    if include_current {
        items.push(MenuItem::new(tr("native.organization.list")).fact(true));
    }
    for org in store.organizations() {
        let org_id = org.id.clone();
        let key = authority.to_owned();
        let selected = active.is_some_and(|m| m.id == org_id);
        if selected && !include_current {
            continue;
        }
        let mut row = MenuItem::new(cloud::machine_name(org))
            .selector(format!("account-organization-{org_id}"))
            .selected(selected)
            .on_click(move |_, cx| {
                cloud::switch_organization(&key, &org_id, cx);
            });
        row = if include_current {
            row.icon_element(cloud::machine_mark(org).into_any_element())
        } else {
            row.icon("users").color(cx.palette().text)
        };
        if let Some(plan) = &org.plan_id {
            let name = tr(&format!("native.plan.name.{}", PlanKey::of(plan).key())).to_owned();
            row = if include_current {
                row.detail(name)
            } else {
                row.trailing(
                    div()
                        .text_size(px(theme::ty().left.meta))
                        .text_color(cx.palette().muted)
                        .child(name),
                )
            };
        }
        if selected {
            row = row.trailing(crate::ui::components::Icon::new("check"));
        }
        items.push(row);
    }
    if !include_current && !items.is_empty() {
        let title = tr("native.organization.switch");
        items.insert(
            0,
            MenuItem::new(title).fact(true).label_view(
                div()
                    .text_size(px(theme::ty().left.meta))
                    .text_color(cx.palette().muted)
                    .child(title)
                    .into_any_element(),
            ),
        );
    }
    let create = MenuItem::new(tr("native.organization.create"))
        .icon("plus")
        .on_click(on_create);
    items.push(if include_current {
        create
    } else {
        create.color(cx.palette().text)
    });
    items
}
