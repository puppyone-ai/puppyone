//! Shared User / Account presentation facade over the process-wide
//! [`crate::features::cloud::account`] kernel.
//!
//! Consumed by BOTH outer workspace shells — IDE View ([`super::chrome`]) and
//! ADE View ([`super::agent_sidebar`]) — so authentication state, avatar marks,
//! sign-in triggers, and the Account menu are decoupled from any single view.
use crate::{
    cloud::auth::Status,
    features::{cloud::account as auth, flags},
    localization::t as tr,
    ui::components::{Menu, MenuItem, MenuVariant, PersonMark},
    workspace::cloud::machines::{mark_initial, mark_tone},
};
use gpui::*;

const MENU_WIDTH: f32 = 220.;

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

/// Populates the shared Account menu (email fact row → Account → Settings → Sign out)
/// reused identically by IDE View's Header and ADE View's left sidebar footer.
pub(in crate::app) fn fill_account_menu(
    menu: Menu,
    email: String,
    muted: Rgba,
    on_account: impl Fn(&mut Window, &mut App) + 'static,
    on_settings: impl Fn(&mut Window, &mut App) + 'static,
) -> Menu {
    menu.variant(MenuVariant::Project)
        .min_w(px(MENU_WIDTH))
        .max_w(px(320.))
        .item(MenuItem::new(email).fact(true).color(muted))
        .separator()
        .items([
            MenuItem::new(tr("settings.sidebar.account")).on_click(on_account),
            MenuItem::new(tr("creative.title")).on_click(|window, cx| {
                window.dispatch_action(
                    Box::new(crate::features::sub_theme_catalog::OpenCreative),
                    cx,
                )
            }),
            MenuItem::new(tr("shell.navigation.settings")).on_click(on_settings),
        ])
        .separator()
        .item(MenuItem::new(tr("settings.account.signOut")).on_click(|_, cx| sign_out(cx)))
}
