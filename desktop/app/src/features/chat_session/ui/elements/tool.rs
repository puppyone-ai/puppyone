//! `AgentToolGlyph`, `AgentActivityShell`'s quiet single-line step row, and
//! step subject / metadata. Keeps the chat first screen calm: uniform 16px
//! left tool glyphs in one tone, 13px step rows, 12px subtle metadata,
//! right-side hover chevrons, and zero pass/fail checkmarks or alert badges
//! on step rows.
use super::super::activity::agent_activity_views::{
    AgentToolGlyphKind, StepIcon, StepMetadata, StepSubject,
};
use super::super::theme::AgentTheme;
use super::*;
use crate::theme;
use crate::ui::components::Icon;
use gpui_kit::base::h_flex;

/// Step-row typography and icon geometry: uniform 16px left glyph column and
/// 14px right hover-chevron slot; sizes come from the single source in `elements/mod.rs`.
const STEP_ICON_SIZE: f32 = TOOL_GLYPH;
const STEP_ICON_STROKE: f32 = TOOL_GLYPH_STROKE;
const CHEVRON_SIZE: f32 = TOOL_ICON;
const STEP_ROW_HEIGHT: f32 = 26.;
const NESTED_STEP_ROW_HEIGHT: f32 = 24.;
const STEP_FONT_SIZE: f32 = TOOL_STEP_FONT_SIZE;
const STEP_LINE_HEIGHT: f32 = TOOL_STEP_LINE_HEIGHT;
const STEP_META_FONT_SIZE: f32 = TOOL_DETAIL_FONT_SIZE;

/// `AgentToolGlyph`: one calm 16px Lucide icon per tool type in one tone
/// for every state; switches to a spinning ring (`loader-circle`) while the
/// step is actively running.
pub fn tool_glyph(
    id: impl Into<SharedString>,
    kind: AgentToolGlyphKind,
    active: bool,
    color: Rgba,
) -> AnyElement {
    let id: SharedString = id.into();
    if active {
        return Icon::new("loader-circle")
            .with_size(px(STEP_ICON_SIZE))
            .stroke(STEP_ICON_STROKE)
            .color(color)
            .spinning(ElementId::Name(format!("{id}-spin").into()))
            .into_any_element();
    }
    let name = match kind {
        AgentToolGlyphKind::List => "folder",
        AgentToolGlyphKind::Read => "file-text",
        AgentToolGlyphKind::Search => "search",
        AgentToolGlyphKind::Explore => "compass",
        AgentToolGlyphKind::Edit => "pencil",
        AgentToolGlyphKind::Write => "file-plus-2",
        AgentToolGlyphKind::Command => "square-terminal",
        AgentToolGlyphKind::Fetch => "globe-2",
        AgentToolGlyphKind::Generic => "wrench",
    };
    Icon::new(name)
        .with_size(px(STEP_ICON_SIZE))
        .stroke(STEP_ICON_STROKE)
        .color(color)
        .into_any_element()
}

/// Compass icon for folded `Explored` rows in the uniform left icon column.
pub fn explore_icon(a: &AgentTheme) -> AnyElement {
    Icon::new("compass")
        .with_size(px(STEP_ICON_SIZE))
        .stroke(STEP_ICON_STROKE)
        .color(a.tool_glyph)
        .into_any_element()
}

/// Stacked-steps icon for folded `N steps done` rows in the uniform left
/// icon column.
pub fn settled_icon(a: &AgentTheme) -> AnyElement {
    Icon::new("layers")
        .with_size(px(STEP_ICON_SIZE))
        .stroke(STEP_ICON_STROKE)
        .color(a.tool_glyph)
        .into_any_element()
}

/// The icon slot of a step line: every tool icon shares one calm gray tone
/// in every state (never red, never brighter while active); active steps
/// spin.
pub fn step_icon(id: impl Into<SharedString>, icon: StepIcon, a: &AgentTheme) -> AnyElement {
    match icon {
        StepIcon::Glyph { kind, active } => tool_glyph(id, kind, active, a.tool_glyph),
        StepIcon::Brain => Icon::new("brain")
            .with_size(px(STEP_ICON_SIZE))
            .stroke(STEP_ICON_STROKE)
            .color(a.tool_glyph)
            .into_any_element(),
        StepIcon::ListTodo => Icon::new("list-todo")
            .with_size(px(STEP_ICON_SIZE))
            .stroke(STEP_ICON_STROKE)
            .color(a.tool_glyph)
            .into_any_element(),
    }
}

/// Parameters for one quiet tool step row (`step_line`).
pub struct StepLine {
    pub id: SharedString,
    pub icon: AnyElement,
    pub title: String,
    pub subject: Option<AnyElement>,
    pub metadata: Option<AnyElement>,
    pub expandable: bool,
    pub expanded: bool,
    pub disclosure: DisclosureFrame,
    pub active: bool,
    pub nested: bool,
}

/// One quiet step line: 14px icon column, verb, truncating object, subtle
/// right-side metadata, and a far-right hover/expanded chevron slot.
pub fn step_line(props: StepLine, a: &AgentTheme) -> Stateful<Div> {
    let a = *a;
    let group = SharedString::from(format!("{}-group", props.id));
    let verb_color = if props.active {
        a.tool_active
    } else {
        a.tool_action
    };
    let name = div()
        .flex_none()
        .whitespace_nowrap()
        .text_color(verb_color)
        .group_hover(group.clone(), move |s| s.text_color(a.text))
        .child(props.title);
    let chevron_visible = props.expanded || props.disclosure.animating;
    let chevron_slot = div()
        .w(px(CHEVRON_SIZE))
        .h(px(CHEVRON_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(props.expandable, |d| {
            let angle = props.disclosure.openness * std::f32::consts::FRAC_PI_2;
            let chevron = Icon::new("chevron-right")
                .with_size(px(CHEVRON_SIZE))
                .stroke(1.7)
                .color(a.text_subtle)
                .when(angle > 0.001, |icon| icon.rotate(angle));
            d.opacity(if chevron_visible { 1.0 } else { 0.0 })
                .group_hover(group.clone(), |s| s.opacity(1.0))
                .child(chevron)
        });

    h_flex()
        .id(props.id)
        .group(group.clone())
        .w_full()
        .min_w_0()
        .h(px(if props.nested {
            NESTED_STEP_ROW_HEIGHT
        } else {
            STEP_ROW_HEIGHT
        }))
        .px(px(ROW_PADDING))
        .gap(px(8.))
        .rounded(px(ROW_RADIUS))
        .text_size(px(STEP_FONT_SIZE))
        .line_height(px(STEP_LINE_HEIGHT))
        .text_color(verb_color)
        .when(props.expandable, |d| {
            d.cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(a.row_hover))
        })
        .child(
            div()
                .w(px(STEP_ICON_SIZE))
                .h(px(STEP_ICON_SIZE))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(props.icon),
        )
        .child(name)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_color(a.tool_subject)
                .group_hover(group, move |s| s.text_color(a.text_muted))
                .children(props.subject),
        )
        .children(props.metadata)
        .child(chevron_slot)
}

/// `AgentToolStepPath` / `AgentToolStepCode` / `AgentToolStepText`.
pub fn subject_element(subject: &StepSubject, a: &AgentTheme) -> AnyElement {
    let line = || {
        h_flex()
            .min_w_0()
            .items_baseline()
            .gap(px(6.))
            .overflow_hidden()
    };
    let context = |text: String| {
        div()
            .min_w_0()
            .flex_shrink(100.)
            .truncate()
            .text_color(theme::alpha(a.text_subtle, 0.78))
            .child(text)
    };
    match subject {
        StepSubject::Path { name, folder } => line()
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_0()
                    .max_w_full()
                    .truncate()
                    .child(name.clone()),
            )
            .when(!folder.is_empty(), |d| d.child(context(folder.clone())))
            .into_any_element(),
        StepSubject::Code {
            text,
            context: scope,
        } => line()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::mono())
                    .text_size(px(STEP_META_FONT_SIZE))
                    .child(text.clone()),
            )
            .children(scope.clone().map(context))
            .into_any_element(),
        StepSubject::Text(text) => div()
            .min_w_0()
            .truncate()
            .child(text.clone())
            .into_any_element(),
        StepSubject::Described { text, context: tool } => line()
            .child(div().min_w_0().truncate().child(text.clone()))
            .child(context(tool.clone()))
            .into_any_element(),
    }
}

/// `AgentToolWorkingSummary`'s live part: `· {verb} {target}` after a
/// working run's step count, in the quiet subject tone.
pub fn live_summary(verb: String, subject: Option<&StepSubject>, a: &AgentTheme) -> AnyElement {
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .overflow_hidden()
        .child(div().flex_none().text_color(a.text_subtle).child("·"))
        .child(div().flex_none().whitespace_nowrap().child(verb))
        .children(subject.map(|subject| subject_element(subject, a)))
        .into_any_element()
}

/// Right-side metadata slot: `+12 −3` diff stats or quiet facts (`2 results`).
pub fn metadata_element(metadata: &StepMetadata, a: &AgentTheme) -> Option<AnyElement> {
    match metadata {
        StepMetadata::Facts(text) => Some(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_size(px(STEP_META_FONT_SIZE))
                .text_color(a.text_subtle)
                .child(text.clone())
                .into_any_element(),
        ),
        StepMetadata::DiffStats {
            additions,
            deletions,
        } => Some(
            h_flex()
                .gap(px(5.))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(STEP_META_FONT_SIZE))
                .child(div().text_color(a.diff_added_text).child(additions.clone()))
                .child(
                    div()
                        .text_color(a.diff_removed_text)
                        .child(deletions.clone()),
                )
                .into_any_element(),
        ),
    }
}
