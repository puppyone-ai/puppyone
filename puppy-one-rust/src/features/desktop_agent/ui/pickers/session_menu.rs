//! The session menu: the composer's one trigger and the popover it opens,
//! shared by the launcher's hero composer and an open conversation's
//! composer. On the first screen the Agents (providers) stand as a rail of
//! their marks before the chosen Agent's models; most people only switch
//! the Agent, so it is the first thing in reach. A conversation keeps its
//! Agent to the end, so its menu is the models alone under the Agent's
//! name; an Agent whose models come from several providers lists them
//! provider by provider. Reasoning effort is no standing column: hovering a model (or
//! ArrowRight on it) opens its efforts beside it, and choosing one chooses
//! the model with it. The mode is the last row, opened the same way.
use super::super::agent_theme::AgentTheme;
use super::super::elements::effort_label;
use crate::features::desktop_agent::domain::agent_session_controls::{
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

/// The model list: room for a model name, its effort and the submenu mark.
const MODELS_WIDTH: f32 = 236.;
/// An effort or mode submenu: room for the longest name and its check.
const SUBMENU_WIDTH: f32 = 140.;
/// Above this many models the list offers a filter.
pub const SEARCH_THRESHOLD: usize = 6;
const MENU_MAX_HEIGHT: f32 = 420.;
/// Every control in a composer's bottom row is this tall.
pub const COMPOSER_ACTION: f32 = 28.;

/// A choice the menu reports: which control, and its new value.
pub type ChooseControl = Rc<dyn Fn(AgentSessionControlId, String, &mut Window, &mut App)>;
/// The Agent the person switched to.
pub type ChooseAgent = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// One Agent the menu can switch to.
#[derive(Clone)]
pub struct AgentChoice {
    pub id: String,
    pub label: SharedString,
    pub icon_key: String,
    pub available: bool,
    pub focus: Option<FocusHandle>,
}

/// What the session menu shows. `prefix` names its rows for tests
/// (`{prefix}-model-{index}`, `{prefix}-agent-{id}`, …).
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
    pub on_control: ChooseControl,
    pub disabled: bool,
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
/// type size and one ink, which lifts to the text colour on hover or while
/// its menu is open.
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
            b.child(launcher_icon(
                LauncherIdentity::brand(key),
                true,
                t.dark,
                ink,
            ))
        })
        .child(div().min_w_0().truncate().child(label))
        .when_some(effort, |b, effort| {
            b.child(div().flex_shrink_0().child(effort))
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

    /// Fills `menu` (already wired to its popover's dismissal): the Agent
    /// rail as its leading column, the Agent's name (and a filter) as its
    /// header, the models as its rows, each with its efforts in a submenu,
    /// and the mode as its last row.
    pub fn build(self, menu: Menu, cx: &mut App) -> Menu {
        let pal = cx.palette();
        let prefix = self.prefix;
        let rail = (!self.agents.is_empty()).then(|| self.provider_rail(cx));
        let rail_width = theme::control() + 2. * metric::MENU_PADDING + 1.;
        let width = MODELS_WIDTH + if rail.is_some() { rail_width } else { 0. };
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
        if agent_name.is_some() || search.is_some() {
            menu = menu.header(
                v_flex()
                    .pt(px(metric::MENU_PADDING))
                    .children(agent_name.map(|name| caption(name, inset, cx)))
                    .children(search),
            );
        }

        // Models: a check on the current one; its effort after its name.
        let effort = self
            .control(AgentSessionControlId::Effort)
            .and_then(|c| c.value.clone());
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
                let mut provider: Option<&str> = None;
                for (index, option) in matched.into_iter().enumerate() {
                    // Each provider's models under its name.
                    if let Some(name) = option.provider.as_deref()
                        && provider != Some(name)
                    {
                        provider = Some(name);
                        menu = menu.child_element(div().when(index > 0, |d| d.mt(px(4.))).child(
                            caption(
                                SharedString::from(name.to_owned()),
                                metric::MENU_ITEM_PADDING_INLINE,
                                cx,
                            ),
                        ));
                    }
                    let chosen = control.value.as_deref() == Some(option.value.as_str());
                    menu = menu.item(self.model_row(
                        index,
                        option,
                        chosen,
                        chosen.then(|| effort.clone()).flatten(),
                        cx,
                    ));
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

        // The mode, the last row; its choices beside it.
        if let Some(mode) = self.control(AgentSessionControlId::Mode).cloned() {
            let current = mode
                .options
                .iter()
                .find(|o| mode.value.as_deref() == Some(o.value.as_str()))
                .map(|o| o.label.clone());
            let on_control = self.on_control.clone();
            let disabled = self.disabled;
            let mut row = MenuItem::new(t("puppytwo.picker.mode"))
                .id(SharedString::from(format!("{prefix}-mode")))
                .selector(format!("{prefix}-mode"))
                .disabled(disabled)
                .submenu(move |_, cx| {
                    let choices = mode.options.iter().enumerate().map(|(row, option)| {
                        let value = option.value.clone();
                        let on_control = on_control.clone();
                        choice(
                            format!("{prefix}-mode-{row}"),
                            option.label.clone(),
                            mode.value.as_deref() == Some(option.value.as_str()),
                            disabled,
                            cx,
                        )
                        .on_click(move |window, cx| {
                            on_control(AgentSessionControlId::Mode, value.clone(), window, cx)
                        })
                    });
                    Menu::new(SharedString::from(format!("{prefix}-modes")))
                        .w(px(SUBMENU_WIDTH))
                        .items(choices)
                });
            if let Some(current) = current {
                row = row.detail(current);
            }
            menu = menu.separator().item(row);
        }
        menu
    }

    /// One model's row. A model with reasoning efforts opens them beside it
    /// (hover, click or ArrowRight); choosing one chooses this model with it.
    /// A model without efforts is chosen by its row.
    fn model_row(
        &self,
        index: usize,
        option: &AgentSessionControlOption,
        chosen: bool,
        effort: Option<String>,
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
            .disabled(disabled);
        if chosen {
            row = row.color(cx.palette().text);
        }
        if option.efforts.is_empty() {
            if chosen {
                row = row.trailing(check(cx));
            }
            return row.on_click(move |window, cx| {
                on_control(AgentSessionControlId::Model, model.clone(), window, cx)
            });
        }
        if let Some(effort) = effort.as_deref().filter(|e| !e.is_empty()) {
            row = row.detail(effort_label(effort));
        }
        // Captures show the chosen model's efforts open (`PUPPYONE_LAB_SUBMENU`).
        #[cfg(feature = "dev-capture")]
        let row = row.open_submenu(chosen && std::env::var_os("PUPPYONE_LAB_SUBMENU").is_some());
        let efforts = option.efforts.clone();
        row.submenu(move |_, cx| {
            let choices = efforts.iter().enumerate().map(|(row, value)| {
                let on_control = on_control.clone();
                let (model, value) = (model.clone(), value.clone());
                choice(
                    format!("{prefix}-effort-{row}"),
                    effort_label(&value),
                    chosen && effort.as_deref() == Some(value.as_str()),
                    disabled,
                    cx,
                )
                .on_click(move |window, cx| {
                    if !chosen {
                        on_control(AgentSessionControlId::Model, model.clone(), window, cx);
                    }
                    on_control(AgentSessionControlId::Effort, value.clone(), window, cx);
                })
            });
            Menu::new(SharedString::from(format!("{prefix}-efforts-{index}")))
                .w(px(SUBMENU_WIDTH))
                .items(choices)
        })
    }

    /// The Agents as a column of their marks, the chosen one filled, set
    /// off from the models by a hairline.
    fn provider_rail(&self, cx: &mut App) -> AnyElement {
        let pal = cx.palette();
        let prefix = self.prefix;
        let size = theme::control();
        let rail_selector = format!("{prefix}-agents");
        let mut rail = v_flex()
            .id(SharedString::from(rail_selector.clone()))
            .debug_selector(move || rail_selector.clone())
            .flex_shrink_0()
            .p(px(metric::MENU_PADDING))
            .gap(px(2.))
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
                    .size(px(size))
                    .flex_shrink_0()
                    .rounded(px(metric::CONTROL_RADIUS))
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
                    .child(launcher_icon(
                        LauncherIdentity::brand(&agent.icon_key),
                        false,
                        pal.dark,
                        if chosen { pal.text } else { pal.muted },
                    )),
            );
        }
        rail.into_any_element()
    }
}

/// A caption over the rows: what they choose.
fn caption(text: SharedString, inset: f32, cx: &App) -> Div {
    let m = theme::ty();
    div()
        .h(px(24.))
        .flex()
        .items_center()
        .px(px(inset))
        .text_size(px(m.ui.caption))
        .line_height(px(m.right.caption_line_height))
        .text_color(cx.palette().subtle)
        .truncate()
        .child(text)
}

/// One choice in an effort or mode submenu: a check on the current one.
fn choice(selector: String, label: String, chosen: bool, disabled: bool, cx: &App) -> MenuItem {
    let mut row = MenuItem::new(label)
        .id(SharedString::from(selector.clone()))
        .selector(selector)
        .radio(chosen)
        .disabled(disabled);
    if chosen {
        row = row.color(cx.palette().text).trailing(check(cx));
    }
    row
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
    use crate::features::desktop_agent::domain::agent_session_controls::AgentSessionControlOption;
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
