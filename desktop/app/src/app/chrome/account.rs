//! The signed-in account at the Homepage / IDE Header's end, built over the
//! shared [`crate::app::user_account`] facade.
use super::*;
use crate::{app::user_account, localization::t as tr, ui::components::Menu};
use gpui_kit::base::Selectable as _;

const AVATAR: f32 = 22.;

/// Who is signed in, when someone is.
pub(super) fn email(cx: &App) -> Option<String> {
    user_account::email(cx)
}

impl WindowChrome {
    /// The account's circle, opening its menu.
    pub(super) fn account(&self, email: &str, cx: &mut Context<Self>) -> AnyElement {
        let open = self.popover == Some(Popover::Account);
        let trigger = Button::new("header-account")
            .debug_selector(|| "header-account".into())
            .variant(ButtonVariant::Titlebar)
            .leading(user_account::avatar(email, AVATAR))
            .accessibility_label(tr("settings.sidebar.account"))
            .tooltip(email.to_owned())
            .selected(open)
            .w(px(theme::metric::TITLEBAR_TOOL_ACTION_WIDTH))
            .px(px(0.));
        let wrapper =
            div()
                .relative()
                .ml(px(4.))
                .child(self.header_popover(Popover::Account, trigger, cx));
        if cx.reduce_motion() || crate::platform::accessibility::reduce_motion() {
            wrapper.into_any_element()
        } else {
            wrapper
                .with_animation(
                    SharedString::from(format!("header-account-enter-{email}")),
                    Animation::new(std::time::Duration::from_millis(220))
                        .with_easing(|t| crate::ui::motion::cubic_bezier(0.22, 1., 0.36, 1., t)),
                    |d, delta| d.left(px(3. * (1. - delta))).opacity(delta),
                )
                .into_any_element()
        }
    }

    /// The account menu's rows: delegated to the shared `user_account` kernel menu.
    pub(super) fn account_menu(&self, cx: &App) -> impl FnOnce(Menu) -> Menu + 'static {
        use crate::ui::appearance::ActiveAppearance as _;
        let host = self.weak.clone();
        let email = user_account::email(cx).unwrap_or_default();
        let muted = cx.palette().muted;
        let go = move |navigate: navigation::Navigate| {
            let host = host.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = host.update(cx, |s, cx| {
                    s.show_popover(None, cx);
                    cx.emit(ChromeEvent::Navigate(navigate.clone()));
                });
            }
        };
        let on_account = go(navigation::Navigate::OpenAccount);
        let on_settings = go(navigation::Navigate::OpenSettings);
        let organizations =
            user_account::organization_items(cx, true, go(navigation::Navigate::CreateSpace));
        move |menu| {
            user_account::fill_account_menu(
                menu.min_w(px(220.)).max_w(px(320.)),
                email,
                muted,
                None,
                organizations,
                on_account,
                on_settings,
            )
        }
    }
}
