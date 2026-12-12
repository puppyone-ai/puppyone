//! Unified `团队可见 | 只有我` segmented visibility toggle rendered inside the
//! composer toolbar leading slot across BOTH the New Chat Launcher
//! (`app/agent_bench/composer.rs`) and empty Team Cloud conversations
//! (`ComposerView`).
use crate::features::chat_session::AgentTheme;
use crate::features::chat_session::session_menu::COMPOSER_ACTION;
use crate::localization::t;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

type ToggleHandler = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Compact segmented control (`团队可见 | 只有我`) sized to [`COMPOSER_ACTION`].
#[derive(IntoElement)]
pub struct VisibilityToggle {
    id_salt: u64,
    group_selector: SharedString,
    team_selector: SharedString,
    private_selector: SharedString,
    is_shared: bool,
    on_change: ToggleHandler,
}

impl VisibilityToggle {
    pub fn new(
        is_shared: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id_salt: 0,
            group_selector: "hosted-channel-toggle".into(),
            team_selector: "hosted-channel-team".into(),
            private_selector: "hosted-channel-private".into(),
            is_shared,
            on_change: Rc::new(on_change),
        }
    }

    #[allow(dead_code)]
    pub fn id_salt(mut self, salt: u64) -> Self {
        self.id_salt = salt;
        self
    }

    #[allow(dead_code)]
    pub fn selectors(
        mut self,
        group: impl Into<SharedString>,
        team: impl Into<SharedString>,
        private: impl Into<SharedString>,
    ) -> Self {
        self.group_selector = group.into();
        self.team_selector = team.into();
        self.private_selector = private.into();
        self
    }
}

impl RenderOnce for VisibilityToggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t_pal = cx.palette();
        let a = AgentTheme::new(&t_pal);
        let m = theme::ty();
        let salt = self.id_salt;
        let is_shared = self.is_shared;
        let on_team = self.on_change.clone();
        let on_private = self.on_change;
        let group_selector = self.group_selector;

        let seg = |id_prefix: &'static str,
                   selector: SharedString,
                   icon: &'static str,
                   label: &'static str,
                   active: bool| {
            let fg = if active { a.text } else { a.text_muted };
            let bg = if active {
                a.user_message_surface
            } else {
                theme::fade(t_pal.hover, 0.)
            };
            h_flex()
                .id((id_prefix, salt))
                .debug_selector(move || selector.to_string())
                .h(px(COMPOSER_ACTION - 4.))
                .px(px(7.))
                .gap(px(4.))
                .items_center()
                .rounded(px((metric::CONTROL_RADIUS - 2.).max(4.)))
                .bg(bg)
                .text_size(px(m.left.meta))
                .line_height(px(m.right.meta_line_height))
                .text_color(fg)
                .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                .cursor(theme::clickable_cursor())
                .when(!active, |d| d.hover(move |s| s.text_color(a.text)))
                .child(Icon::new(icon).with_size(px(12.)).color(fg))
                .child(t(label))
        };

        h_flex()
            .id(("chat-visibility-toggle", salt))
            .debug_selector(move || group_selector.to_string())
            .h(px(COMPOSER_ACTION))
            .p(px(2.))
            .gap(px(2.))
            .items_center()
            .rounded(px(metric::CONTROL_RADIUS))
            .border_1()
            .border_color(a.border_subtle)
            .bg(a.control_surface)
            .child(
                seg(
                    "chat-visibility-team",
                    self.team_selector,
                    "users",
                    "cloud.agent.task.teamVisible",
                    is_shared,
                )
                .on_click(move |_, window, cx| on_team(true, window, cx)),
            )
            .child(
                seg(
                    "chat-visibility-private",
                    self.private_selector,
                    "lock-keyhole",
                    "cloud.agent.task.onlyMe",
                    !is_shared,
                )
                .on_click(move |_, window, cx| on_private(false, window, cx)),
            )
    }
}
