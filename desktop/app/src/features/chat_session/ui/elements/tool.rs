//! `AgentToolGlyph`, `AgentActivityShell`'s quiet single-line step row, and
//! step subject / metadata. Keeps the chat first screen calm: uniform 14px
//! left tool icons, 13px step rows, 12px subtle metadata, right-side hover
//! chevrons, and zero pass/fail checkmarks or alert badges on step rows.
use super::super::activity::agent_activity_views::{
    AgentToolGlyphKind, StepIcon, StepMetadata, StepSubject,
};
use super::super::theme::AgentTheme;
use super::*;
use crate::theme;
use crate::theme::visuals;
use crate::ui::components::Icon;
use gpui_kit::base::h_flex;

/// `AgentToolGlyph`: one calm 14px Lucide icon per tool type, uniformly gray;
/// switches to a spinning ring (`loader-circle`) while the step is actively
/// running.
pub fn tool_glyph(
    id: impl Into<SharedString>,
    kind: AgentToolGlyphKind,
    active: bool,
    color: Rgba,
) -> AnyElement {
    let id: SharedString = id.into();
    if active {
        return Icon::new("loader-circle")
            .with_size(px(visuals::tools().icon))
            .stroke(1.85)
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
        .with_size(px(visuals::tools().icon))
        .stroke(visuals::tools().icon_stroke)
        .color(color)
        .into_any_element()
}

/// Compass icon for folded `Explored` rows in the uniform left icon column.
pub fn explore_icon(a: &AgentTheme) -> AnyElement {
    Icon::new("compass")
        .with_size(px(visuals::tools().icon))
        .stroke(visuals::tools().icon_stroke)
        .color(a.tool_step)
        .into_any_element()
}

/// Terminal icon for folded `Ran N commands` rows in the uniform left icon column.
pub fn command_group_icon(a: &AgentTheme) -> AnyElement {
    Icon::new("square-terminal")
        .with_size(px(visuals::tools().icon))
        .stroke(visuals::tools().icon_stroke)
        .color(a.tool_step)
        .into_any_element()
}

/// The icon slot of a step line: every tool icon shares one calm gray tone
/// (never red or mixed with chevrons); active steps spin.
pub fn step_icon(id: impl Into<SharedString>, icon: StepIcon, a: &AgentTheme) -> AnyElement {
    match icon {
        StepIcon::Glyph { kind, active } => {
            let color = if active { a.tool_active } else { a.tool_step };
            tool_glyph(id, kind, active, color)
        }
        StepIcon::Brain => Icon::new("brain")
            .with_size(px(visuals::tools().icon))
            .stroke(visuals::tools().icon_stroke)
            .color(a.tool_step)
            .into_any_element(),
        StepIcon::ListTodo => Icon::new("list-todo")
            .with_size(px(visuals::tools().icon))
            .stroke(visuals::tools().icon_stroke)
            .color(a.tool_step)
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
        a.tool_step
    };
    let name = div()
        .flex_none()
        .whitespace_nowrap()
        .text_color(verb_color)
        .group_hover(group.clone(), move |s| s.text_color(a.text))
        .child(props.title);
    let chevron_visible = props.expanded || props.disclosure.animating;
    let chevron_slot = div()
        .w(px(visuals::tools().icon))
        .h(px(visuals::tools().icon))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(props.expandable, |d| {
            let angle = props.disclosure.openness * std::f32::consts::FRAC_PI_2;
            let chevron = Icon::new("chevron-right")
                .with_size(px(visuals::tools().icon))
                .stroke(1.7)
                .color(a.tool_step)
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
            visuals::tools().nested_height
        } else {
            visuals::tools().row_height
        }))
        .px(px(visuals::tools().row_padding))
        .gap(px(visuals::tools().group_gap))
        .rounded(px(visuals::tools().row_radius))
        .text_size(px(visuals::tools().step_font))
        .line_height(px(visuals::tools().step_line))
        .text_color(verb_color)
        .when(props.expandable, |d| {
            d.cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(a.row_hover))
        })
        .child(
            div()
                .w(px(visuals::tools().icon))
                .h(px(visuals::tools().icon))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(props.active, |slot| {
                    slot.debug_selector(|| "agent-tool-active".into())
                })
                .child(props.icon),
        )
        .child(name)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_color(a.tool_step)
                .group_hover(group, move |s| s.text_color(a.text_muted))
                .children(props.subject),
        )
        .children(props.metadata)
        .child(chevron_slot)
}

/// A settled run of steps folded in place between what the agent says: one
/// quiet sentence (`Ran 2 commands, edited 1 file`) and a chevron, no icon,
/// the text on the paragraph's left edge. The same height as a step line, so
/// it keeps the work gap above and below.
pub fn work_summary_line(
    id: impl Into<SharedString>,
    summary: String,
    disclosure: DisclosureFrame,
    a: &AgentTheme,
) -> Stateful<Div> {
    let a = *a;
    let id: SharedString = id.into();
    let group = SharedString::from(format!("{id}-group"));
    let angle = disclosure.openness * std::f32::consts::FRAC_PI_2;
    h_flex()
        .id(id)
        .group(group.clone())
        .w_full()
        .min_w_0()
        .h(px(visuals::tools().row_height))
        .px(px(visuals::tools().row_padding))
        .gap(px(visuals::spacing().tight))
        .rounded(px(visuals::tools().row_radius))
        .text_size(px(visuals::tools().step_font))
        .line_height(px(visuals::tools().step_line))
        .text_color(a.text_meta)
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(a.row_hover))
        .child(
            div()
                .min_w_0()
                .truncate()
                .group_hover(group.clone(), move |s| s.text_color(a.text_muted))
                .child(summary),
        )
        .child(
            Icon::new("chevron-right")
                .with_size(px(visuals::tools().icon - 1.))
                .stroke(1.7)
                .color(a.text_meta)
                .group_hover_color(group, a.text_muted)
                .when(angle > 0.001, |icon| icon.rotate(angle)),
        )
}

/// `AgentToolStepPath` / `AgentToolStepCode` / `AgentToolStepText`.
pub fn subject_element(subject: &StepSubject, a: &AgentTheme) -> AnyElement {
    let line = || {
        h_flex()
            .min_w_0()
            .items_baseline()
            .gap(px(visuals::spacing().inline))
            .overflow_hidden()
    };
    let context = |text: String| {
        div()
            .min_w_0()
            .flex_shrink(100.)
            .truncate()
            .text_color(a.tool_step)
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
                    .text_size(px(visuals::tools().detail_font))
                    .child(text.clone()),
            )
            .children(scope.clone().map(context))
            .into_any_element(),
        StepSubject::Text(text) => div()
            .min_w_0()
            .truncate()
            .child(text.clone())
            .into_any_element(),
    }
}

/// Right-side metadata slot: `+12 −3` diff stats or quiet facts (`2 results`).
pub fn metadata_element(metadata: &StepMetadata, a: &AgentTheme) -> Option<AnyElement> {
    match metadata {
        StepMetadata::Facts(text) => Some(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_size(px(visuals::tools().detail_font))
                .text_color(a.tool_step)
                .child(text.clone())
                .into_any_element(),
        ),
        StepMetadata::DiffStats {
            additions,
            deletions,
        } => Some(
            h_flex()
                .gap(px(visuals::spacing().compact))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(visuals::tools().detail_font))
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
