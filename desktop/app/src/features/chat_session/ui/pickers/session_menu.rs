//! The session menu: the composer's one trigger and the popover it opens,
//! shared by the launcher's hero composer and an open conversation's
//! composer (`ade-empty-chat-picker/v2.8.html`).
//!
//! On the first screen the Agents stand as a 48px rail of their brand marks
//! (in colour) on the left, beside the chosen Agent's flat model list with the
//! reasoning bar at its foot. A conversation keeps its Agent to the end, so its
//! menu is the model list and the bar alone. No captions, no Mode, nothing that
//! opens on hover, no search. Choosing a model keeps the popover open so its
//! reasoning can be set at once; clicking outside or pressing Escape closes it.
//!
//! The card is one fixed height whatever Agent or model is chosen, so the rail's
//! marks never move under the pointer; a long model list scrolls inside it.
mod permission;
pub(crate) use permission::{mode_control, permission_picker};

use super::super::elements::effort_label;
use super::super::theme::AgentTheme;
use super::reasoning_slider::ReasoningFooter;
use crate::features::chat_session::domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use crate::localization::t;
use crate::theme::visuals;
use crate::theme::{self, metric};
use crate::ui::agent_brand_mark::{
    AgentMark, LauncherIdentity, launcher_icon, launcher_icon_at, navigation_mark_with_ink,
};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, Menu, MenuItem, Spinner, tooltip};
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

use po_ui_templates::surface::{Layout, Slot};
/// Controls inside the composer card.
pub const COMPOSER_ACTION: f32 = 28.;
/// Model control below the reply field.
pub const REPLY_PICKER_HEIGHT: f32 = 24.;

#[derive(Clone, Copy)]
pub enum SessionTriggerStyle {
    Toolbar { attention: bool },
    Reply,
}

/// A choice the menu reports: which control, and its new value.
pub type ChooseControl = Rc<dyn Fn(AgentSessionControlId, String, &mut Window, &mut App)>;
/// The Agent the person switched to.
pub type ChooseAgent = Rc<dyn Fn(String, &mut Window, &mut App)>;
/// A button's action: the setup card's sign-in, the footer's sign-out.
pub type MenuAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// One Agent the menu can switch to.
#[derive(Clone)]
pub struct AgentChoice {
    pub id: String,
    pub label: SharedString,
    pub icon_key: String,
    pub available: bool,
    pub focus: Option<FocusHandle>,
    /// The Agent needs the person (to sign in, or to look at why its models
    /// can't be read): its mark carries a "!".
    pub attention: bool,
    /// What the mark's tooltip says after the name (`需要登录`); none says
    /// "needs sign-in" for an Agent wanting attention.
    pub note: Option<SharedString>,
}

/// What a Cloud Agent adds to the menu: who pays for it, the one-time
/// sign-in card shown instead of models until it is signed in on this
/// computer, and the signed-in account under the models.
#[derive(Default)]
pub struct SessionMenuNotice {
    /// Quiet line over the models naming whose plan pays (`用你的 ChatGPT 订阅`).
    pub heading: Option<SharedString>,
    /// Sign-in card shown in place of the models.
    pub setup: Option<SessionMenuSetup>,
    /// One line shown in place of the models when there is no card (e.g. the
    /// CLI listed no models). Empty falls through to the default model row.
    pub message: SharedString,
    /// Signed-in account shown in a quiet footer under the models.
    pub footer_account: Option<SharedString>,
    /// Optional footer action button label (e.g. "Sign out").
    pub footer_action_label: Option<SharedString>,
    /// Callback invoked when the footer action button is clicked.
    pub on_footer_action: Option<MenuAction>,
    /// Show an inline spinner beside [`Self::message`].
    pub loading: bool,
    /// Tint [`Self::message`] in the danger colour.
    pub is_error: bool,
    /// Debug selector for automated UI tests.
    pub selector: &'static str,
}

/// What stands in the models' place when the Agent needs something first
/// (`local-agent-picker/v1.2.html`): one centred block of the Agent's mark,
/// a title, one short line, one button and an optional quiet link. The button
/// runs `on_action`, then closes the menu unless [`Self::keep_open`].
pub struct SessionMenuSetup {
    /// `安装 Cursor Agent`, `第一次在 Trash can 上用 Codex`.
    pub title: SharedString,
    /// `这台电脑还没有它的命令行工具。`
    pub body: SharedString,
    /// `安装`; empty draws no button (an install under way).
    pub action_label: SharedString,
    pub on_action: MenuAction,
    /// The Agent's mark over the title.
    pub icon_key: Option<String>,
    /// The mark carries the "!" of an Agent that needs the person.
    pub attention: bool,
    /// An install's steps, drawn as a bar in the line's place.
    pub steps: Option<[SetupStep; 3]>,
    /// The quiet line under the button (`自己安装 ↗`, `停止`).
    pub link: Option<SetupLink>,
    /// The button keeps the menu open: what it starts shows here.
    pub keep_open: bool,
    /// The button waits (a check under way).
    pub busy: bool,
}

/// One step of an install in [`SessionMenuSetup::steps`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStep {
    Pending,
    Running,
    Done,
}

/// The quiet link under the state block's button.
pub struct SetupLink {
    pub label: SharedString,
    /// Opens a web page: an arrow follows the words.
    pub external: bool,
    pub on_action: MenuAction,
    /// Closes the menu after `on_action`.
    pub dismiss: bool,
    pub disabled: bool,
}

impl SessionMenuSetup {
    pub fn new(
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
        on_action: MenuAction,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            action_label: action_label.into(),
            on_action,
            icon_key: None,
            attention: false,
            steps: None,
            link: None,
            keep_open: false,
            busy: false,
        }
    }
    pub fn mark(mut self, icon_key: impl Into<String>, attention: bool) -> Self {
        self.icon_key = Some(icon_key.into());
        self.attention = attention;
        self
    }
    pub fn steps(mut self, steps: [SetupStep; 3]) -> Self {
        self.steps = Some(steps);
        self
    }
    pub fn link(mut self, link: SetupLink) -> Self {
        self.link = Some(link);
        self
    }
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
}

/// What the session menu shows. `prefix` names its rows for tests
/// (`{prefix}-model-{index}`, `{prefix}-agent-{id}`, `{prefix}-effort-{index}`, …).
pub struct SessionMenu {
    pub prefix: &'static str,
    /// Agents to switch between, as the rail; none in a conversation.
    pub agents: Vec<AgentChoice>,
    /// Agents one install away (their app is here, their CLI is not): greyed
    /// marks under a short hairline at the foot of the rail. Choosing one shows
    /// how to install it; the Agent in use stays.
    pub installable: Vec<AgentChoice>,
    pub current_agent: Option<String>,
    pub on_agent: Option<ChooseAgent>,
    pub controls: Vec<AgentSessionControl>,
    /// The model list is still being read from the Agent.
    pub loading: bool,
    pub on_control: ChooseControl,
    pub disabled: bool,
    /// Optional billing / sign-in notice for a cloud computer's own CLIs.
    pub notice: Option<SessionMenuNotice>,
    /// A quiet note under the models (`你的 Claude Code 设置只允许用默认模型。`).
    pub footnote: Option<SharedString>,
}

/// `label` without the catalog's "(recommended)" / "(default)" suffix.
pub fn clean_model_label(label: &str) -> String {
    for suffix in [
        " (recommended)",
        " (default)",
        " (Recommended)",
        " (Default)",
    ] {
        if let Some(stripped) = label.strip_suffix(suffix) {
            return stripped.trim().to_owned();
        }
    }
    label.to_owned()
}

/// The trigger's words: the chosen model (else `fallback`, the Agent's name)
/// and the reasoning effort when the Agent has one.
pub fn trigger_summary(
    controls: &[AgentSessionControl],
    fallback: &str,
) -> (String, Option<String>) {
    let model = controls
        .iter()
        .find(|c| c.id == AgentSessionControlId::Model)
        .and_then(|c| {
            let value = c
                .value
                .as_deref()
                .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("default"))?;
            c.options.iter().find(|o| o.value == value).map(|o| {
                let label = clean_model_label(&o.label);
                match &o.provider {
                    Some(provider) => format!("{label} · {provider}"),
                    None => label,
                }
            })
        });
    let effort = controls
        .iter()
        .find(|c| c.id == AgentSessionControlId::Effort)
        .and_then(|c| c.value.as_deref())
        .filter(|v| !v.is_empty())
        .map(effort_label);
    (model.unwrap_or_else(|| fallback.to_owned()), effort)
}

pub(crate) fn composer_mark(key: &str, reply: bool, t: &theme::Theme, ink: Rgba) -> Div {
    let size = if reply { theme::ty().left.meta } else { 14. };
    if reply && let Some(mark) = AgentMark::from_icon_key(key) {
        return navigation_mark_with_ink(mark, size, t, ink);
    }
    launcher_icon_at(LauncherIdentity::brand(key), size, t.dark, ink, false)
}

fn trigger_button(
    id: impl Into<ElementId>,
    selector: SharedString,
    accessibility_label: String,
    ink: Rgba,
    open: bool,
    disabled: bool,
    cx: &App,
) -> gpui_kit::base::Button {
    let t = cx.palette();
    let m = theme::ty();
    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(accessibility_label)
        .h(px(COMPOSER_ACTION))
        .min_w_0()
        .px(px(metric::MENU_ITEM_PADDING_INLINE))
        .gap(px(visuals::spacing().inline))
        .rounded(px(metric::CONTROL_RADIUS))
        .text_size(px(m.left.content))
        .line_height(px(m.left.line_height))
        .text_color(ink)
        .when(open, |b| b.bg(t.hover))
        .disabled(disabled)
        .when(disabled, |b| b.opacity(0.45))
        .when(!disabled, |b| {
            b.cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
        })
}

/// Keep the Agent mark beside the model at both toolbar and footer sizes.
#[allow(clippy::too_many_arguments)]
pub fn session_trigger(
    id: impl Into<ElementId>,
    selector: impl Into<SharedString>,
    icon_key: Option<&str>,
    (label, effort): (String, Option<String>),
    open: bool,
    disabled: bool,
    style: SessionTriggerStyle,
    cx: &App,
) -> gpui_kit::base::Button {
    let reply = matches!(style, SessionTriggerStyle::Reply);
    let attention = matches!(style, SessionTriggerStyle::Toolbar { attention: true });
    let t = cx.palette();
    let selector: SharedString = selector.into();
    let mut a11y = format!("{} {}", label, effort.clone().unwrap_or_default());
    if attention {
        a11y = format!("{} — {}", a11y.trim_end(), t_needs_sign_in());
    }
    let badge_selector = format!("{selector}-attention");
    let ink = if open {
        t.text
    } else if reply {
        t.ink_tertiary()
    } else {
        t.ink_secondary()
    };
    trigger_button(id, selector, a11y, ink, open, disabled, cx)
        .when(reply, |b| {
            b.h(px(REPLY_PICKER_HEIGHT))
                .gap(px(visuals::spacing().tight))
                .text_size(px(theme::ty().left.meta))
        })
        .when_some(icon_key, |b, key| {
            b.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(
                        composer_mark(key, reply, &t, ink)
                            .when(open || attention, |d| d.opacity(1.)),
                    )
                    .when(attention, |d| {
                        d.child(
                            attention_badge(AgentTheme::new(&t).composer_surface, cx)
                                .debug_selector(move || badge_selector.clone())
                                .absolute()
                                .top(px(-4.))
                                .right(px(-5.)),
                        )
                    }),
            )
        })
        .child(div().min_w_0().truncate().child(label))
        .when_some(effort, |b, effort| {
            b.child(
                div()
                    .flex_shrink_0()
                    .text_color(if open {
                        t.ink_secondary()
                    } else {
                        t.ink_tertiary()
                    })
                    .child(effort),
            )
        })
        .child(
            Icon::new("chevron-down")
                .with_size(px(12.))
                .stroke(2.)
                .color(ink),
        )
}

fn t_needs_sign_in() -> &'static str {
    t("puppytwo.picker.needsSignIn")
}

/// The "!" on the mark of an Agent that needs the person: a small amber disc,
/// ringed in the colour of what it sits on (`ring`) so it reads on any mark.
pub fn attention_badge(ring: Rgba, cx: &App) -> Div {
    let pal = cx.palette();
    div()
        .size(px(11.))
        .rounded_full()
        .border_1()
        .border_color(ring)
        .bg(pal.warning)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(visuals::labels().tiny))
        .line_height(px(visuals::lines().badge))
        .font_weight(FontWeight::BOLD)
        .text_color(gpui::white())
        .child("!")
}

/// Initial rows for a new chat and the shared limit before scrolling.
pub const PROMPT_ROWS: (usize, usize) = (2, 7);

/// The new-chat prompt starts with room for two lines.
pub fn configure_prompt(input: &mut TextInput, cx: &mut App) {
    configure_prompt_rows(input, PROMPT_ROWS.0, cx);
}

/// Enter sends, Shift+Enter breaks the line, pasted files become references.
pub(crate) fn configure_prompt_rows(input: &mut TextInput, min_rows: usize, cx: &mut App) {
    let size = theme::ty().left.content;
    input.prompt_text = Some((size, size * 1.5));
    input.placeholder_color = Some(|t| AgentTheme::new(t).composer_placeholder);
    input.min_height = size * 1.5 * min_rows as f32;
    input.appearance = false;
    input.submit_on_enter = true;
    input.paste_files = true;
    input.set_rows(min_rows, PROMPT_ROWS.1, cx);
}

/// The prompt's block inside the card, with the same insets in every
/// composer (tighter on top when attachments sit above it).
pub fn composer_prompt(below_media: bool, skin: &crate::features::ui_templates::Skin) -> Div {
    use po_ui_templates::surface::{Region, Slot};
    let editor = skin.root(Region::Composer).find(Slot::Editor);
    let mut prompt = div().w_full().min_w_0();
    if let Some(node) = editor {
        prompt = node.paint.apply(prompt, false);
        // With attachments, keep the compact gap between fields.
        if below_media && let Some(bottom) = prompt.style().padding.bottom {
            prompt = prompt.pt(bottom);
        }
    }
    let size = theme::ty().left.content;
    prompt.text_size(px(size)).line_height(px(size * 1.5))
}

/// The card's bottom row: `[+] … [session trigger][send]`.
pub fn composer_toolbar() -> Div {
    h_flex().w_full().items_center()
}

/// The composer card around the prompt: the product's card radius, the chat
/// canvas surface inside its border (stronger while focused), with no outer
/// drop shadow.
pub fn composer_frame(a: &AgentTheme, focused: bool) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .border_color(a.composer_edge(focused))
        .bg(a.composer_surface)
}

/// The square well behind the composer's send / stop glyph.
pub fn composer_action_well(surface: Rgba) -> Div {
    div()
        .size(px(COMPOSER_ACTION))
        .rounded(px(metric::CONTROL_RADIUS))
        .bg(surface)
        .flex()
        .items_center()
        .justify_center()
}

impl SessionMenu {
    fn control(&self, id: AgentSessionControlId) -> Option<&AgentSessionControl> {
        self.controls
            .iter()
            .find(|c| c.id == id && !c.options.is_empty())
    }

    /// Fills `menu` (already wired to its popover's dismissal): the Agent rail
    /// as its leading column, the flat model list as its rows, and the reasoning
    /// bar of the chosen model as its footer.
    pub fn build_with_rows(
        self,
        menu: Menu,
        layout: &Layout,
        row: Option<po_ui_templates::native::RenderRegion<po_ui_templates::native::ModelRowUi>>,
        cx: &mut App,
    ) -> Menu {
        let pal = cx.palette();
        let prefix = self.prefix;
        let root = &layout.root;
        let rail_style = &root
            .find(Slot::ProviderRail)
            .expect("validated provider rail")
            .paint;
        let button = &root
            .find(Slot::ProviderButton)
            .expect("validated provider button")
            .paint;
        let rail = (!self.agents.is_empty() || !self.installable.is_empty())
            .then(|| self.provider_rail(layout, cx));
        let width = f32::from(layout.metrics.width.expect("resolved models width"))
            + if rail.is_some() {
                f32::from(rail_style.width_px().expect("resolved rail width"))
            } else {
                0.
            };
        let n = self.agents.len() + self.installable.len();
        let divider = if self.installable.is_empty() || self.agents.is_empty() {
            0.
        } else {
            RAIL_DIVIDER + f32::from(root.gap_px())
        };
        let rail_height = f32::from(rail_style.vertical_inset())
            + n as f32 * f32::from(button.height_px().expect("resolved button height"))
            + n.saturating_sub(1) as f32 * f32::from(root.gap_px())
            + divider;
        let height =
            f32::from(layout.metrics.menu_height.expect("resolved menu height")).max(rail_height);
        let mut menu = root
            .paint
            .apply(menu, false)
            .when_some(root.paint.background, |m, bg| {
                m.fill(theme::template_color(bg))
            })
            .when_some(root.paint.radius_px(), |m, r| m.radius(f32::from(r)))
            .w(px(width))
            .h(px(height))
            .keyboard_navigation()
            .absorb_mouse_down();
        if let Some(rail) = rail {
            menu = menu.leading(rail);
        }

        let models = self.control(AgentSessionControlId::Model);
        // No caption naming the Agent over its versions: the rail already shows
        // which one is chosen. A Cloud Agent's header says whose plan pays
        // (`用你的 ChatGPT 订阅`).
        if let Some(heading) = self.notice.as_ref().and_then(|n| n.heading.clone()) {
            let inset = metric::MENU_ITEM_PADDING_INLINE + metric::MENU_PADDING;
            menu = menu.header(
                v_flex()
                    .pt(px(metric::MENU_PADDING))
                    .child(caption_with_badge(heading, None, inset, cx)),
            );
        }

        let blocking_notice = self
            .notice
            .as_ref()
            .is_some_and(|n| !n.message.is_empty() || n.setup.is_some());

        // Flat list of models: no sub-group headers, no hover submenus, inline
        // provider tag only for multi-provider harnesses, check on the active
        // row. Clicking stays open so reasoning can be tuned right below.
        match models {
            Some(control) => {
                for (index, option) in control.options.iter().enumerate() {
                    let chosen = control.value.as_deref() == Some(option.value.as_str());
                    let mut item = self.model_row(index, option, chosen, cx);
                    if let Some(render) = row {
                        item = item.label_view(render(&mut po_ui_templates::native::ModelRowUi {
                            inks: crate::features::ui_templates::inks(&pal),
                            label: clean_model_label(&option.label).into(),
                            provider: option.provider.clone().map(Into::into),
                            selected: chosen,
                            disabled: self.disabled,
                        }));
                    }
                    menu = menu.item(item);
                }
                if let Some(note) = self.footnote.clone() {
                    menu = menu.child_element(render_footnote(prefix, note, cx));
                }
            }
            None if blocking_notice => {
                if let Some(notice) = self.notice.as_ref() {
                    // The block fills the column inside the rows' padding, so
                    // it sits at the column's centre.
                    let header = if notice.heading.is_some() {
                        metric::MENU_PADDING + 28.
                    } else {
                        0.
                    };
                    let inner = height - header - 2. * (metric::MENU_PADDING + 1.);
                    let panel = match notice.setup.as_ref() {
                        Some(setup) => render_setup_card(
                            prefix,
                            notice.selector,
                            setup,
                            menu.dismissal(),
                            self.disabled,
                            inner,
                            cx,
                        ),
                        None => render_notice_panel(prefix, notice, cx),
                    };
                    menu = menu.child_element(panel);
                }
            }
            None if self.loading => {
                menu = menu.item(
                    MenuItem::new(t("puppytwo.picker.loadingModels"))
                        .selector(format!("{prefix}-models-loading"))
                        .fact(true)
                        .color(pal.subtle),
                );
            }
            None => {
                menu = menu.item(
                    MenuItem::new(t("puppytwo.picker.defaultModel"))
                        .selector(format!("{prefix}-model-default"))
                        .fact(true)
                        .color(pal.text)
                        .trailing(check(cx)),
                );
            }
        }

        // The chosen model's reasoning bar; nothing for a model without efforts.
        let effort_control = self.control(AgentSessionControlId::Effort);
        let reasoning_footer = (!self.loading)
            .then(|| {
                let active_model = models.and_then(|c| {
                    c.options
                        .iter()
                        .find(|o| c.value.as_deref() == Some(o.value.as_str()))
                        .or_else(|| c.options.first())
                });
                let efforts = active_model
                    .map(|o| o.efforts.clone())
                    .filter(|e| !e.is_empty())
                    .or_else(|| {
                        effort_control.map(|c| c.options.iter().map(|o| o.value.clone()).collect())
                    })
                    .filter(|e| !e.is_empty())?;
                let default_effort = active_model
                    .and_then(|o| o.default_effort.clone())
                    .or_else(|| efforts.first().cloned());
                let current = effort_control
                    .and_then(|c| c.value.clone())
                    .filter(|v| efforts.iter().any(|e| e == v))
                    .or_else(|| default_effort.clone());
                let on_control = self.on_control.clone();
                Some(ReasoningFooter {
                    prefix,
                    efforts,
                    current,
                    default_effort,
                    disabled: self.disabled,
                    on_select: Rc::new(move |value, window, cx| {
                        on_control(AgentSessionControlId::Effort, value, window, cx)
                    }),
                })
            })
            .flatten();

        let account_footer = (!blocking_notice)
            .then_some(self.notice.as_ref())
            .flatten()
            .filter(|n| n.footer_account.is_some() || n.footer_action_label.is_some())
            .map(|n| render_account_footer(prefix, n, self.disabled, cx));

        if reasoning_footer.is_some() || account_footer.is_some() {
            menu = menu.footer(
                v_flex()
                    .w_full()
                    .children(reasoning_footer)
                    .children(account_footer),
            );
        }

        menu
    }

    /// One flat model row: name, optional subtle provider tag for multi-provider
    /// harnesses, trailing check when chosen. Clicking selects the model while
    /// keeping the popover open so reasoning effort can be adjusted in place.
    fn model_row(
        &self,
        index: usize,
        option: &AgentSessionControlOption,
        chosen: bool,
        cx: &App,
    ) -> MenuItem {
        let prefix = self.prefix;
        let disabled = self.disabled;
        let on_control = self.on_control.clone();
        let model = option.value.clone();
        let mut row = MenuItem::new(clean_model_label(&option.label))
            .id(SharedString::from(format!("{prefix}-model-{index}")))
            .selector(format!("{prefix}-model-{index}"))
            .radio(chosen)
            .disabled(disabled)
            .stay_open();
        if let Some(provider) = option.provider.as_deref().filter(|p| !p.is_empty()) {
            row = row.detail(provider.to_owned());
        }
        if chosen {
            row = row.color(cx.palette().text).trailing(check(cx));
        }
        row.on_click(move |window, cx| {
            on_control(AgentSessionControlId::Model, model.clone(), window, cx)
        })
    }

    /// The Agents as a 48px column of their 18px coloured brand marks, the
    /// chosen one tinted at full opacity, set off from the models by a hairline;
    /// under a short hairline, the greyed marks of Agents one install away.
    fn provider_rail(&self, layout: &Layout, cx: &mut App) -> AnyElement {
        let root = &layout.root;
        let rail_style = &root
            .find(Slot::ProviderRail)
            .expect("validated provider rail")
            .paint;
        let pal = cx.palette();
        let prefix = self.prefix;
        let rail_selector = format!("{prefix}-agents");
        let mut rail = v_flex()
            .id(SharedString::from(rail_selector.clone()))
            .debug_selector(move || rail_selector.clone())
            .flex_shrink_0()
            .gap(px(root.gap_px().into()))
            .border_r_1()
            .border_color(pal.divider)
            .map(|el| rail_style.apply(el, false));
        for agent in &self.agents {
            rail = rail.child(self.rail_button(agent, false, layout, cx));
        }
        if !self.installable.is_empty() {
            if !self.agents.is_empty() {
                let selector = format!("{prefix}-agents-installable");
                rail = rail.child(
                    div()
                        .debug_selector(move || selector.clone())
                        .flex_shrink_0()
                        .w(px(20.))
                        .h(px(1.))
                        .my(px((RAIL_DIVIDER - 1.) / 2.))
                        .mx_auto()
                        .bg(pal.divider),
                );
            }
            for agent in &self.installable {
                rail = rail.child(self.rail_button(agent, true, layout, cx));
            }
        }
        rail.into_any_element()
    }

    /// One mark of the rail. An Agent one install away (`installable`) is
    /// drawn grey and faint, and choosing it only shows how to install it.
    fn rail_button(
        &self,
        agent: &AgentChoice,
        installable: bool,
        layout: &Layout,
        cx: &mut App,
    ) -> gpui_kit::base::Button {
        let button = &layout
            .root
            .find(Slot::ProviderButton)
            .expect("validated provider button")
            .paint;
        let pal = cx.palette();
        let prefix = self.prefix;
        let chosen = self.current_agent.as_deref() == Some(agent.id.as_str());
        let id = agent.id.clone();
        let on_agent = self.on_agent.clone();
        let selector = format!("{prefix}-agent-{}", agent.id);
        let hover = pal.hover;
        let attention = agent.attention;
        let badge_selector = format!("{selector}-attention");
        let note = if installable {
            Some(SharedString::from(t("puppytwo.picker.notInstalled")))
        } else {
            agent
                .note
                .clone()
                .or_else(|| attention.then(|| t_needs_sign_in().into()))
        };
        let label = match note {
            Some(note) if installable => SharedString::from(format!("{} · {note}", agent.label)),
            Some(note) => SharedString::from(format!("{} — {note}", agent.label)),
            None => agent.label.clone(),
        };
        let mark = if installable {
            launcher_icon_at(
                LauncherIdentity::brand(&agent.icon_key),
                18.,
                pal.dark,
                pal.muted,
                true,
            )
            .opacity(if chosen { 0.55 } else { 0.45 })
        } else {
            launcher_icon(
                LauncherIdentity::brand(&agent.icon_key),
                false,
                pal.dark,
                if chosen { pal.text } else { pal.muted },
            )
            .when(chosen, |d| d.opacity(1.))
        };
        gpui_kit::base::Button::new(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .accessibility_label(label.clone())
            .relative()
            .when_some(agent.focus.clone(), |b, focus| b.track_focus(&focus))
            .selected(chosen)
            .map(|el| button.apply(el, false))
            .flex_shrink_0()
            .when(chosen, |b| b.bg(pal.hover))
            .disabled(!agent.available || self.on_agent.is_none())
            .when(!agent.available, |b| b.opacity(0.4))
            .when(agent.available && !chosen, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover))
            })
            .tooltip(tooltip(label))
            .on_click(move |_, window, cx| {
                if let Some(choose) = &on_agent {
                    choose(id.clone(), window, cx);
                }
            })
            .child(mark)
            .when(attention, |b| {
                b.child(
                    attention_badge(pal.menu_bg, cx)
                        .debug_selector(move || badge_selector.clone())
                        .absolute()
                        .top(px(3.))
                        .right(px(3.)),
                )
            })
    }
}

/// The short hairline between the rail's Agents and those one install away,
/// with its margins.
const RAIL_DIVIDER: f32 = 9.;

/// The quiet note under the models: why the list is what it is.
fn render_footnote(prefix: &'static str, note: SharedString, cx: &App) -> AnyElement {
    let pal = cx.palette();
    let m = theme::ty();
    let selector = format!("{prefix}-models-note");
    div()
        .debug_selector(move || selector.clone())
        .flex_shrink_0()
        .mx(px(metric::MENU_ITEM_PADDING_INLINE - 1.))
        .mt(px(visuals::spacing().inline))
        .pt(px(visuals::spacing().normal))
        .border_t_1()
        .border_color(pal.divider)
        .text_size(px(m.ui.caption))
        .line_height(px(visuals::lines().compact))
        .text_color(pal.subtle)
        .child(note)
        .into_any_element()
}

/// A caption over the rows with an optional subtle badge pill on the right.
fn caption_with_badge(
    text: SharedString,
    badge: Option<SharedString>,
    inset: f32,
    cx: &App,
) -> Div {
    let pal = cx.palette();
    let m = theme::ty();
    h_flex()
        .h(px(28.))
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(visuals::spacing().normal))
        .px(px(inset))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(m.ui.caption))
                .line_height(px(m.right.caption_line_height))
                .text_color(pal.subtle)
                .truncate()
                .child(text),
        )
        .when_some(badge, |row, badge| {
            row.child(
                div()
                    .flex_shrink_0()
                    .px(px(visuals::spacing().inline))
                    .py(px(visuals::spacing().stroke))
                    .rounded_full()
                    .bg(pal.hover)
                    .text_size(px(visuals::labels().detail))
                    .line_height(px(visuals::lines().tag))
                    .text_color(pal.muted)
                    .child(badge),
            )
        })
}

/// One status line inside the model column (e.g. the CLI listed no models).
fn render_notice_panel(prefix: &'static str, notice: &SessionMenuNotice, cx: &App) -> AnyElement {
    let pal = cx.palette();
    let m = theme::ty();
    let selector = notice.selector;
    v_flex()
        .id(SharedString::from(format!("{prefix}-{selector}")))
        .debug_selector(move || selector.into())
        .w_full()
        .px(px(visuals::spacing().section))
        .py(px(visuals::spacing().content))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(visuals::spacing().normal))
                .when(notice.loading, |row| {
                    row.child(
                        div()
                            .mt(px(visuals::spacing().micro))
                            .flex_shrink_0()
                            .child(Spinner::new(
                                SharedString::from(format!("{prefix}-notice-spinner")),
                                pal.border,
                                pal.subtle,
                            )),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(m.ui.caption))
                        .line_height(px(visuals::lines().compact))
                        .text_color(if notice.is_error {
                            pal.danger
                        } else {
                            pal.muted
                        })
                        .child(notice.message.clone()),
                ),
        )
        .into_any_element()
}

/// The state block in the models' place (`local-agent-picker/v1.2.html`):
/// the Agent's 28px mark (with its "!"), a 14px title, one 12px line or an
/// install's step bar, one button, and a quiet link, centred in the column's
/// `height`.
fn render_setup_card(
    prefix: &'static str,
    selector: &'static str,
    setup: &SessionMenuSetup,
    dismiss: Option<MenuAction>,
    disabled: bool,
    height: f32,
    cx: &App,
) -> AnyElement {
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);
    let m = theme::ty();
    let caption = m.ui.caption;
    let action_selector = format!("{prefix}-setup-action");
    let link_selector = format!("{prefix}-setup-link");
    let mark_selector = format!("{prefix}-setup-mark");
    let on_action = setup.on_action.clone();
    let keep_open = setup.keep_open;
    let label = setup.action_label.clone();
    let button_hover = theme::alpha(a.text, 0.88);
    let button_off = disabled || setup.busy;
    let mark = setup.icon_key.as_deref().map(|key| {
        div()
            .debug_selector(move || mark_selector.clone())
            .relative()
            .flex_shrink_0()
            .child(
                launcher_icon_at(LauncherIdentity::brand(key), 28., pal.dark, pal.text, false)
                    .opacity(1.),
            )
            .when(setup.attention, |d| {
                d.child(
                    attention_badge(pal.menu_bg, cx)
                        .size(px(13.))
                        .text_size(px(visuals::labels().badge))
                        .line_height(px(visuals::lines().small))
                        .absolute()
                        .top(px(-3.))
                        .right(px(-5.)),
                )
            })
    });
    let has_mark = mark.is_some();
    let steps = setup.steps.map(|steps| {
        let rest = theme::alpha(pal.text, 0.12);
        h_flex()
            .debug_selector(|| "setup-steps".into())
            .mt(px(visuals::spacing().panel))
            .w(px(180.))
            .h(px(6.))
            .gap(px(visuals::spacing().micro))
            .children(steps.iter().enumerate().map(move |(index, step)| {
                div()
                    .flex_1()
                    .h_full()
                    .when(index == 0, |d| d.rounded_l(px(2.)))
                    .when(index == 2, |d| d.rounded_r(px(2.)))
                    .bg(match step {
                        SetupStep::Done => pal.accent,
                        SetupStep::Running => theme::alpha(pal.accent, 0.45),
                        SetupStep::Pending => rest,
                    })
            }))
    });
    let body = (!setup.body.is_empty()).then(|| {
        div()
            .mt(px(visuals::spacing().tight))
            .w_full()
            .text_size(px(caption))
            .line_height(px(caption * 1.5))
            .text_color(pal.muted)
            .text_center()
            .line_clamp(2)
            .child(setup.body.clone())
    });
    let button = (!label.is_empty()).then(|| {
        gpui_kit::base::Button::new(SharedString::from(action_selector.clone()))
            .debug_selector(move || action_selector.clone())
            .accessibility_label(label.clone())
            .mt(px(visuals::spacing().panel))
            .h(px(28.))
            .min_w(px(132.))
            .px(px(visuals::spacing().dialog))
            .rounded(px(visuals::corners().field))
            .bg(a.text)
            .text_size(px(caption))
            .font_weight(FontWeight::MEDIUM)
            .text_color(pal.text_inverse)
            .disabled(button_off)
            .when(button_off, |b| b.opacity(0.5))
            .when(!button_off, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(button_hover))
            })
            .on_click({
                let dismiss = dismiss.clone();
                move |_, window, cx| {
                    on_action(window, cx);
                    if !keep_open && let Some(dismiss) = dismiss.as_ref() {
                        dismiss(window, cx);
                    }
                }
            })
            .child(label.clone())
    });
    let link = setup.link.as_ref().map(|link| {
        let on_link = link.on_action.clone();
        let closes = link.dismiss;
        let off = disabled || link.disabled;
        let (rest, hover) = (pal.muted, pal.text);
        let group = SharedString::from(format!("{prefix}-setup-link-group"));
        gpui_kit::base::Button::new(SharedString::from(link_selector.clone()))
            .debug_selector(move || link_selector.clone())
            .accessibility_label(link.label.clone())
            .group(group.clone())
            .mt(px(visuals::spacing().content))
            .h(px(16.))
            .gap(px(visuals::spacing().mark))
            .text_size(px(caption))
            .line_height(px(visuals::lines().dense))
            .text_color(rest)
            .disabled(off)
            .when(off, |b| b.opacity(0.5))
            .when(!off, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(move |s| s.text_color(hover))
                    .on_click({
                        let dismiss = dismiss.clone();
                        move |_, window, cx| {
                            on_link(window, cx);
                            if closes && let Some(dismiss) = dismiss.as_ref() {
                                dismiss(window, cx);
                            }
                        }
                    })
            })
            .child(link.label.clone())
            .when(link.external, |b| {
                b.child(
                    Icon::new("arrow-up-right")
                        .with_size(px(11.))
                        .stroke(1.8)
                        .color(rest)
                        .group_hover_color(group, hover),
                )
            })
    });
    v_flex()
        .id(SharedString::from(format!("{prefix}-{selector}")))
        .debug_selector(move || selector.into())
        .w_full()
        .h(px(height.max(0.)))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(visuals::spacing().indent))
        .pb(px(visuals::spacing().inline))
        .children(mark)
        .child(
            div()
                .when(has_mark, |d| {
                    d.mt(px(visuals::components().composer.model_menu_gap))
                })
                .w_full()
                .text_size(px(m.ui.body))
                .line_height(px(visuals::lines().heading))
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.text)
                .text_center()
                .child(setup.title.clone()),
        )
        .children(steps.is_none().then_some(body).flatten())
        .children(steps)
        .children(button)
        .children(link)
        .into_any_element()
}

/// Quiet signed-in account summary and Sign-out action shown below Reasoning/Mode
/// for a cloud computer's own CLIs so users always see where the CLI is
/// signed in.
fn render_account_footer(
    prefix: &'static str,
    notice: &SessionMenuNotice,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let pal = cx.palette();
    let m = theme::ty();
    let container_selector = format!("{prefix}-account-footer");
    let action_selector = format!("{prefix}-account-signout");
    let hover_bg = pal.hover;
    let danger_fg = pal.danger;
    h_flex()
        .id(SharedString::from(container_selector.clone()))
        .debug_selector(move || container_selector.clone())
        .w_full()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(px(visuals::spacing().normal))
        .border_t_1()
        .border_color(pal.divider)
        .px(px(visuals::spacing().panel))
        .py(px(visuals::spacing().normal))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(m.ui.caption))
                .line_height(px(m.right.caption_line_height))
                .text_color(pal.subtle)
                .child(notice.footer_account.clone().unwrap_or_default()),
        )
        .when_some(
            notice
                .footer_action_label
                .clone()
                .zip(notice.on_footer_action.clone()),
            |row, (label, on_action)| {
                let sel = action_selector.clone();
                row.child(
                    gpui_kit::base::Button::new(SharedString::from(sel.clone()))
                        .debug_selector(move || sel.clone())
                        .accessibility_label(label.clone())
                        .h(px(22.))
                        .px(px(visuals::spacing().normal))
                        .rounded(px(visuals::corners().button))
                        .text_size(px(m.ui.caption))
                        .text_color(pal.muted)
                        .disabled(disabled)
                        .when(!disabled, |b| {
                            b.cursor(theme::clickable_cursor())
                                .hover(move |s| s.bg(hover_bg).text_color(danger_fg))
                        })
                        .on_click(move |_, window, cx| {
                            on_action(window, cx);
                        })
                        .child(label),
                )
            },
        )
        .into_any_element()
}

fn check(cx: &App) -> AnyElement {
    Icon::new("check")
        .with_size(px(14.))
        .stroke(2.)
        .color(cx.palette().text)
        .into_any_element()
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/pickers/session_menu.rs"]
mod unit_tests;
