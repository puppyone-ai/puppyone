//! The session menu: the composer's one trigger and the popover it opens,
//! shared by the launcher's hero composer and an open conversation's
//! composer (`ade-empty-chat-picker/v2.2.html`).
//!
//! On the first screen the Agents stand as a 48px rail of their brand marks on the left
//! beside the chosen Agent's flat model list and bottom Reasoning slider. A
//! conversation keeps its Agent to the end, so its menu shows the models and
//! Reasoning slider under the Agent's name (plus a compact inline Mode toggle
//! when the runtime offers more than one mode). Choosing a model keeps the
//! popover open so reasoning effort can be adjusted immediately; clicking
//! outside or pressing Escape closes it.
use super::super::theme::AgentTheme;
use super::super::elements::effort_label;
use super::reasoning_slider::ReasoningFooter;
use crate::features::chat_session::domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use crate::localization::t;
use crate::theme::{self, metric};
use crate::ui::agent_brand_mark::{LauncherIdentity, launcher_icon};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, Menu, MenuItem, Spinner, tooltip};
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

/// Right column width: model list + reasoning slider (`356px` total with the
/// `48px` agent rail, `308px` standalone in an open conversation).
const MODELS_WIDTH: f32 = 308.;
/// Left agent rail width (`8px` padding + `32px` icon button + `8px` padding).
const RAIL_WIDTH: f32 = 48.;
/// Above this many models the list offers a filter.
pub const SEARCH_THRESHOLD: usize = 6;
const MENU_MAX_HEIGHT: f32 = 420.;
/// Every control in a composer's bottom row is this tall.
pub const COMPOSER_ACTION: f32 = 28.;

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

/// The first-use card: what this is, what the person does, one button. The
/// button runs `on_action`, then closes the menu.
pub struct SessionMenuSetup {
    /// `第一次在 Trash can 上用 Codex`.
    pub title: SharedString,
    /// `登录一次 ChatGPT 就能用。Codex 会顺带装到这台云电脑上。`
    pub body: SharedString,
    /// `登录 ChatGPT`.
    pub action_label: SharedString,
    pub on_action: MenuAction,
}

/// What the session menu shows. `prefix` names its rows for tests
/// (`{prefix}-model-{index}`, `{prefix}-agent-{id}`, `{prefix}-effort-{index}`, …).
pub struct SessionMenu {
    pub prefix: &'static str,
    /// Agents to switch between, as the rail; none in a conversation.
    pub agents: Vec<AgentChoice>,
    pub current_agent: Option<String>,
    pub on_agent: Option<ChooseAgent>,
    /// The model column's caption when there is no rail to name the Agent
    /// (a conversation's own Agent).
    pub models_caption: Option<SharedString>,
    pub controls: Vec<AgentSessionControl>,
    /// The model list is still being read from the Agent.
    pub loading: bool,
    /// Filters the models when there are more than [`SEARCH_THRESHOLD`].
    pub query: Option<Entity<TextInput>>,
    /// Whether to show an inline Mode toggle in the footer when the runtime
    /// offers multiple modes (shown in active conversations, omitted on the
    /// empty-chat launcher).
    pub show_mode: bool,
    pub on_control: ChooseControl,
    pub disabled: bool,
    /// Optional status / OAuth / install notice for Cloud Personal BYO Agents.
    pub notice: Option<SessionMenuNotice>,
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

fn trigger_button(
    id: impl Into<ElementId>,
    selector: SharedString,
    accessibility_label: String,
    open: bool,
    disabled: bool,
    cx: &App,
) -> (gpui_kit::base::Button, Rgba) {
    let t = cx.palette();
    let m = theme::ty();
    let ink = if open { t.text } else { t.muted };
    let button = gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(accessibility_label)
        .h(px(COMPOSER_ACTION))
        .min_w_0()
        .px(px(metric::MENU_ITEM_PADDING_INLINE))
        .gap(px(6.))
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
        });
    (button, ink)
}

/// The composer's session trigger: `[mark] Model  Effort ⌄` in the prompt's
/// type size with its 14px brand mark; lifts to the text colour on
/// hover or while its menu is open.
pub fn session_trigger(
    id: impl Into<ElementId>,
    selector: impl Into<SharedString>,
    icon_key: Option<&str>,
    (label, effort): (String, Option<String>),
    open: bool,
    disabled: bool,
    cx: &App,
) -> gpui_kit::base::Button {
    let t = cx.palette();
    let a11y = format!("{} {}", label, effort.clone().unwrap_or_default());
    let (button, ink) = trigger_button(id, selector.into(), a11y, open, disabled, cx);
    button
        .when_some(icon_key, |b, key| {
            b.child(
                launcher_icon(LauncherIdentity::brand(key), true, t.dark, ink)
                    .when(open, |d| d.opacity(1.)),
            )
        })
        .child(div().min_w_0().truncate().child(label))
        .when_some(effort, |b, effort| {
            b.child(
                div()
                    .flex_shrink_0()
                    .text_color(if open { t.muted } else { t.subtle })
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

/// The composer's session trigger while local Agents or models are loading:
/// `[spinner] Loading models… ⌄` in the exact same slot and geometry as
/// [`session_trigger`].
pub fn loading_session_trigger(
    id: impl Into<ElementId>,
    selector: impl Into<SharedString>,
    spinner_id: impl Into<ElementId>,
    discovery_selector: Option<&'static str>,
    open: bool,
    disabled: bool,
    cx: &App,
) -> gpui_kit::base::Button {
    let p = cx.palette();
    let label = t("puppytwo.picker.loadingModels");
    let (button, ink) = trigger_button(id, selector.into(), label.to_owned(), open, disabled, cx);
    let indicator = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when_some(discovery_selector, |d, sel| {
            d.debug_selector(move || sel.into())
        })
        .child(Spinner::new(spinner_id, p.border, p.subtle));
    button
        .child(indicator)
        .child(div().min_w_0().truncate().child(label))
        .child(
            Icon::new("chevron-down")
                .with_size(px(12.))
                .stroke(2.)
                .color(ink),
        )
}

/// The prompt's rows in every composer: two at rest, growing to seven
/// before it scrolls.
pub const PROMPT_ROWS: (usize, usize) = (2, 7);

/// Every composer's prompt field: conversation type size, [`PROMPT_ROWS`],
/// Enter sends (Shift+Enter breaks the line), pasted files become references.
pub fn configure_prompt(input: &mut TextInput, cx: &mut App) {
    let size = theme::ty().left.content;
    input.prompt_text = Some((size, size * 1.5));
    input.placeholder_color = Some(|t| AgentTheme::new(t).composer_placeholder);
    input.min_height = size * 1.5 * PROMPT_ROWS.0 as f32;
    input.appearance = false;
    input.submit_on_enter = true;
    input.paste_files = true;
    input.set_rows(PROMPT_ROWS.0, PROMPT_ROWS.1, cx);
}

/// The prompt's block inside the card, with the same insets in every
/// composer (tighter on top when attachments sit above it).
pub fn composer_prompt(below_media: bool) -> Div {
    let size = theme::ty().left.content;
    div()
        .w_full()
        .min_w_0()
        .pt(px(if below_media { 6. } else { 12. }))
        .pb(px(6.))
        .px(px(10.))
        .text_size(px(size))
        .line_height(px(size * 1.5))
}

/// The card's bottom row: `[+] … [session trigger][send]`.
pub fn composer_toolbar() -> Div {
    h_flex()
        .w_full()
        .items_center()
        .gap(px(2.))
        .pt(px(2.))
        .pb(px(6.))
        .px(px(6.))
}

/// The composer card around the prompt: the product's card radius, the chat
/// canvas surface inside its border (stronger while focused), with no outer
/// drop shadow.
pub fn composer_frame(a: &AgentTheme, focused: bool) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .rounded(px(metric::CARD_RADIUS))
        .border_1()
        .border_color(if focused {
            a.composer_border_focus
        } else {
            a.composer_border
        })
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

    /// Fills `menu` (already wired to its popover's dismissal): the Agent rail as its leading column, the Agent's name (and optional search
    /// filter) as its header, the flat model list as its rows, and the
    /// discrete Reasoning slider (plus optional active-chat Mode strip) as its
    /// footer.
    pub fn build(self, menu: Menu, cx: &mut App) -> Menu {
        let pal = cx.palette();
        let prefix = self.prefix;
        let rail = (!self.agents.is_empty()).then(|| self.provider_rail(cx));
        let width = MODELS_WIDTH + if rail.is_some() { RAIL_WIDTH } else { 0. };
        let mut menu = menu
            .w(px(width))
            .max_h(px(MENU_MAX_HEIGHT))
            .keyboard_navigation()
            .absorb_mouse_down();
        if let Some(rail) = rail {
            menu = menu.leading(rail);
        }

        // The Agent's name over its models, and a filter once there are many.
        let agent_name = self
            .current_agent
            .as_ref()
            .and_then(|id| self.agents.iter().find(|a| &a.id == id))
            .map(|a| a.label.clone())
            .or_else(|| self.models_caption.clone());
        let models = self.control(AgentSessionControlId::Model);
        let searchable = models.is_some_and(|c| c.options.len() > SEARCH_THRESHOLD);
        let query = self
            .query
            .as_ref()
            .filter(|_| searchable)
            .map(|q| q.read(cx).text().trim().to_lowercase())
            .unwrap_or_default();
        let inset = metric::MENU_ITEM_PADDING_INLINE + metric::MENU_PADDING;
        let search = self.query.clone().filter(|_| searchable).map(|input| {
            h_flex()
                .h(px(theme::control()))
                .mx(px(metric::MENU_PADDING))
                .px(px(metric::MENU_ITEM_PADDING_INLINE))
                .gap(px(8.))
                .rounded(px(metric::CONTROL_RADIUS))
                .bg(pal.hover)
                .text_size(px(theme::ty().ui.control))
                .child(
                    Icon::new("search")
                        .with_size(px(13.))
                        .stroke(2.)
                        .color(pal.subtle),
                )
                .child(div().flex_1().min_w_0().child(input))
        });
        // A Cloud Agent's caption says whose plan pays (`用你的 ChatGPT 订阅`);
        // any other Agent's names it.
        let caption = self
            .notice
            .as_ref()
            .and_then(|n| n.heading.clone())
            .or_else(|| agent_name.clone());
        if caption.is_some() || search.is_some() {
            let header_row = caption.map(|caption| caption_with_badge(caption, None, inset, cx));
            menu = menu.header(
                v_flex()
                    .pt(px(metric::MENU_PADDING))
                    .children(header_row)
                    .children(search),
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
                let matched: Vec<_> = control
                    .options
                    .iter()
                    .filter(|option| {
                        query.is_empty()
                            || option.label.to_lowercase().contains(&query)
                            || option.value.to_lowercase().contains(&query)
                            || option
                                .provider
                                .as_deref()
                                .is_some_and(|p| p.to_lowercase().contains(&query))
                            || option
                                .keywords
                                .as_deref()
                                .is_some_and(|k| k.to_lowercase().contains(&query))
                    })
                    .collect();
                if matched.is_empty() {
                    menu = menu.item(
                        MenuItem::new(t("puppytwo.picker.noMatchingModels"))
                            .fact(true)
                            .color(pal.subtle),
                    );
                }
                for (index, option) in matched.into_iter().enumerate() {
                    let chosen = control.value.as_deref() == Some(option.value.as_str());
                    menu = menu.item(self.model_row(index, option, chosen, cx));
                }
            }
            None if blocking_notice => {
                if let Some(notice) = self.notice.as_ref() {
                    let panel = match notice.setup.as_ref() {
                        Some(setup) => render_setup_card(
                            prefix,
                            notice.selector,
                            setup,
                            menu.dismissal(),
                            self.disabled,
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

        // Bottom Reasoning slider (for the chosen model) + optional compact
        // inline Mode toggle in active conversations.
        let effort_control = self.control(AgentSessionControlId::Effort);
        let reasoning_footer = (!self.loading)
            .then(|| {
                let active_model = models.and_then(|c| {
                    c.options
                        .iter()
                        .find(|o| c.value.as_deref() == Some(o.value.as_str()))
                        .or_else(|| c.options.first())
                });
                if active_model.is_none() && effort_control.is_none() {
                    return None;
                }
                let model_label = active_model
                    .and_then(|o| {
                        if o.value.eq_ignore_ascii_case("default") {
                            agent_name.as_ref().map(|n| n.to_string())
                        } else {
                            Some(clean_model_label(&o.label))
                        }
                    })
                    .or_else(|| agent_name.as_ref().map(|n| n.to_string()))
                    .unwrap_or_else(|| t("puppytwo.picker.defaultModel").to_owned());
                let efforts = active_model
                    .map(|o| o.efforts.clone())
                    .filter(|e| !e.is_empty())
                    .or_else(|| {
                        effort_control.map(|c| c.options.iter().map(|o| o.value.clone()).collect())
                    })
                    .unwrap_or_default();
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
                    model_label,
                    efforts,
                    current,
                    default_effort,
                    fallback_track_width: MODELS_WIDTH - 32.,
                    disabled: self.disabled,
                    on_select: Rc::new(move |value, window, cx| {
                        on_control(AgentSessionControlId::Effort, value, window, cx)
                    }),
                })
            })
            .flatten();

        let mode_footer = self
            .show_mode
            .then(|| self.control(AgentSessionControlId::Mode))
            .flatten()
            .filter(|mode| mode.options.len() > 1)
            .map(|mode| self.mode_strip(mode, cx));

        let account_footer = (!blocking_notice)
            .then(|| self.notice.as_ref())
            .flatten()
            .filter(|n| n.footer_account.is_some() || n.footer_action_label.is_some())
            .map(|n| render_account_footer(prefix, n, self.disabled, cx));

        if reasoning_footer.is_some() || mode_footer.is_some() || account_footer.is_some() {
            menu = menu.footer(
                v_flex()
                    .w_full()
                    .children(reasoning_footer)
                    .children(mode_footer)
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

    /// Compact inline segmented Mode strip for active conversations (never a
    /// hover fly-out submenu).
    fn mode_strip(&self, mode: &AgentSessionControl, cx: &App) -> AnyElement {
        let pal = cx.palette();
        let m = theme::ty();
        let prefix = self.prefix;
        let disabled = self.disabled;
        let container_selector = format!("{prefix}-mode");
        let mut pills = h_flex().items_center().gap(px(4.));
        for (row, option) in mode.options.iter().enumerate() {
            let chosen = mode.value.as_deref() == Some(option.value.as_str());
            let value = option.value.clone();
            let on_control = self.on_control.clone();
            let selector = format!("{prefix}-mode-{row}");
            let hover_bg = pal.hover;
            let text_col = pal.text;
            pills = pills.child(
                gpui_kit::base::Button::new(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .accessibility_label(option.label.clone())
                    .selected(chosen)
                    .h(px(24.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(m.ui.caption))
                    .line_height(px(m.right.caption_line_height))
                    .text_color(if chosen { pal.text } else { pal.muted })
                    .when(chosen, |b| b.bg(pal.hover))
                    .disabled(disabled)
                    .when(disabled, |b| b.opacity(0.45))
                    .when(!disabled && !chosen, |b| {
                        b.cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(hover_bg).text_color(text_col))
                    })
                    .on_click(move |_, window, cx| {
                        on_control(AgentSessionControlId::Mode, value.clone(), window, cx);
                    })
                    .child(option.label.clone()),
            );
        }
        h_flex()
            .id(SharedString::from(container_selector.clone()))
            .debug_selector(move || container_selector.clone())
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .border_t_1()
            .border_color(pal.divider)
            .px(px(16.))
            .py(px(10.))
            .child(
                div()
                    .text_size(px(m.ui.caption))
                    .line_height(px(m.right.caption_line_height))
                    .text_color(pal.subtle)
                    .child(t("puppytwo.picker.mode")),
            )
            .child(pills)
            .into_any_element()
    }

    /// The Agents as a 48px column of their 18px coloured brand marks, the
    /// chosen one tinted at full opacity, set off from the models by a hairline.
    fn provider_rail(&self, cx: &mut App) -> AnyElement {
        let pal = cx.palette();
        let prefix = self.prefix;
        let rail_selector = format!("{prefix}-agents");
        let mut rail = v_flex()
            .id(SharedString::from(rail_selector.clone()))
            .debug_selector(move || rail_selector.clone())
            .w(px(RAIL_WIDTH))
            .flex_shrink_0()
            .p(px(8.))
            .gap(px(4.))
            .border_r_1()
            .border_color(pal.divider);
        for agent in &self.agents {
            let chosen = self.current_agent.as_deref() == Some(agent.id.as_str());
            let id = agent.id.clone();
            let on_agent = self.on_agent.clone();
            let selector = format!("{prefix}-agent-{}", agent.id);
            let hover = pal.hover;
            rail = rail.child(
                gpui_kit::base::Button::new(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .accessibility_label(agent.label.clone())
                    .when_some(agent.focus.clone(), |b, focus| b.track_focus(&focus))
                    .selected(chosen)
                    .size(px(32.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .when(chosen, |b| b.bg(pal.hover))
                    .disabled(!agent.available || self.on_agent.is_none())
                    .when(!agent.available, |b| b.opacity(0.4))
                    .when(agent.available && !chosen, |b| {
                        b.cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(hover))
                    })
                    .tooltip(tooltip(agent.label.clone()))
                    .on_click(move |_, window, cx| {
                        if let Some(choose) = &on_agent {
                            choose(id.clone(), window, cx);
                        }
                    })
                    .child(
                        launcher_icon(
                            LauncherIdentity::brand(&agent.icon_key),
                            false,
                            pal.dark,
                            if chosen { pal.text } else { pal.muted },
                        )
                        .when(chosen, |d| d.opacity(1.)),
                    ),
            );
        }
        rail.into_any_element()
    }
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
        .gap(px(8.))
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
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(999.))
                    .bg(pal.hover)
                    .text_size(px(10.5))
                    .line_height(px(14.))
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
        .px(px(12.))
        .py(px(10.))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(8.))
                .when(notice.loading, |row| {
                    row.child(div().mt(px(2.)).flex_shrink_0().child(Spinner::new(
                        SharedString::from(format!("{prefix}-notice-spinner")),
                        pal.border,
                        pal.subtle,
                    )))
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(m.ui.caption))
                        .line_height(px(17.))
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

/// The first-use card in the model column: title, one sentence, one primary
/// button that starts the sign-in and closes the menu.
fn render_setup_card(
    prefix: &'static str,
    selector: &'static str,
    setup: &SessionMenuSetup,
    dismiss: Option<MenuAction>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);
    let m = theme::ty();
    let action_selector = format!("{prefix}-setup-action");
    let on_action = setup.on_action.clone();
    let label = setup.action_label.clone();
    let button_hover = theme::alpha(a.text, 0.88);
    div()
        .id(SharedString::from(format!("{prefix}-{selector}")))
        .debug_selector(move || selector.into())
        .w_full()
        .p(px(4.))
        .child(
            v_flex()
                .w_full()
                .p(px(12.))
                .gap(px(10.))
                .rounded(px(metric::CARD_RADIUS))
                .bg(pal.hover)
                .child(
                    v_flex()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(m.ui.body))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.text)
                                .child(setup.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(m.ui.caption))
                                .line_height(px(17.))
                                .text_color(pal.muted)
                                .child(setup.body.clone()),
                        ),
                )
                .child(
                    gpui_kit::base::Button::new(SharedString::from(action_selector.clone()))
                        .debug_selector(move || action_selector.clone())
                        .accessibility_label(label.clone())
                        .h(px(28.))
                        .w_full()
                        .px(px(10.))
                        .rounded(px(metric::CONTROL_RADIUS))
                        .bg(a.text)
                        .text_size(px(m.ui.caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text_inverse)
                        .disabled(disabled)
                        .when(!disabled, |b| {
                            b.cursor(theme::clickable_cursor())
                                .hover(move |s| s.bg(button_hover))
                        })
                        .on_click(move |_, window, cx| {
                            on_action(window, cx);
                            if let Some(dismiss) = dismiss.as_ref() {
                                dismiss(window, cx);
                            }
                        })
                        .child(label),
                ),
        )
        .into_any_element()
}

/// Quiet signed-in account summary and Sign-out action shown below Reasoning/Mode
/// for Cloud Personal BYO Agents so users always see which isolated cloud account
/// is active and can revoke/switch it cleanly.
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
        .gap(px(8.))
        .border_t_1()
        .border_color(pal.divider)
        .px(px(16.))
        .py(px(8.))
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
                        .px(px(8.))
                        .rounded(px(6.))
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
mod tests {
    use super::*;
    use crate::features::chat_session::domain::session_controls::AgentSessionControlOption;
    use core::prelude::v1::test;

    fn control(
        id: AgentSessionControlId,
        value: &str,
        options: &[(&str, &str)],
    ) -> AgentSessionControl {
        AgentSessionControl {
            id,
            value: Some(value.to_owned()),
            options: options
                .iter()
                .map(|(value, label)| AgentSessionControlOption {
                    value: (*value).to_owned(),
                    label: (*label).to_owned(),
                    ..Default::default()
                })
                .collect(),
        }
    }

    /// The trigger names the chosen model without the catalog's suffix and
    /// the effort beside it; an Agent without a chosen model shows its name.
    #[test]
    fn the_trigger_names_the_model_then_the_effort() {
        crate::localization::set_current("en");
        let controls = vec![
            control(
                AgentSessionControlId::Model,
                "gpt-5.4",
                &[("gpt-5.4", "GPT-5.4 (recommended)"), ("o3", "o3")],
            ),
            control(
                AgentSessionControlId::Effort,
                "high",
                &[("low", "low"), ("high", "high")],
            ),
        ];
        let (label, effort) = trigger_summary(&controls, "Codex");
        assert_eq!(label, "GPT-5.4");
        assert_eq!(effort.as_deref(), Some(effort_label("high").as_str()));

        let default = vec![control(
            AgentSessionControlId::Model,
            "default",
            &[("default", "Default")],
        )];
        assert_eq!(
            trigger_summary(&default, "Claude Code"),
            ("Claude Code".to_owned(), None)
        );
        assert_eq!(trigger_summary(&[], "Pi"), ("Pi".to_owned(), None));
    }
}
