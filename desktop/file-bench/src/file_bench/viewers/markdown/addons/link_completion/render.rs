//! The suggestion list: a menu surface under (or over) the caret's row
//! with one row per suggestion — a file's icon, name and dimmed folder, a
//! heading indented by its level, a column's header — the highlighted row
//! filled. Only the rows in view are built.
use super::accept;
use crate::{
    file_bench::{
        engines::view::EditorView,
        viewers::markdown::core::interaction::link_completion::{
            self as port, Kind, Model, PADDING, ROW,
        },
    },
    localization,
    theme::{self, Theme},
    ui::components::{FileIcon, SurfaceFrame},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(super) struct Input<'a> {
    pub model: &'a Rc<Model>,
    pub highlight: usize,
    pub list: &'a UniformListScrollHandle,
    pub dark: bool,
}

/// How far a heading row moves in per level below the first.
const LEVEL_INDENT: f32 = 12.;
const ICON: f32 = 16.;

/// The caret row the list hangs from (the target's start), in the
/// editor's coordinates.
fn anchor(view: &EditorView, at: usize) -> Option<(f32, f32, f32)> {
    let layout = view.layout()?;
    if !layout.covers(at) {
        return None;
    }
    let origin = layout.bounds.origin;
    let caret = layout.caret(at, false);
    let top = f32::from(caret.row_top - origin.y);
    Some((
        f32::from(caret.x - origin.x),
        top,
        top + f32::from(caret.row_height),
    ))
}

pub(super) fn list(
    input: Input<'_>,
    view: &EditorView,
    cx: &mut Context<EditorView>,
) -> Option<AnyElement> {
    let Input {
        model,
        highlight,
        list,
        dark,
    } = input;
    let t = Theme::new(dark);
    let size = view.layout()?.bounds.size;
    let pane = (f32::from(size.width), f32::from(size.height));
    let row = anchor(view, model.trigger.start)?;
    let count = model.suggestions.len();
    let (left, top, width, height) = port::place(row, pane, count)?;
    let entity = cx.entity().downgrade();
    let rows_model = model.clone();
    let rows = uniform_list("md-link-completion-list", count, move |range, _, _| {
        range
            .map(|index| {
                let suggestion = &rows_model.suggestions[index];
                let highlighted = index == highlight;
                let entity = entity.clone();
                let label: SharedString = suggestion.label.clone().into();
                let mut row = div()
                    .id(("md-link-completion-item", index))
                    .debug_selector(move || format!("md-link-completion-item:{index}"))
                    .role(Role::ListBoxOption)
                    .aria_label(label.clone())
                    .aria_selected(highlighted)
                    .h(px(ROW))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(theme::metric::MENU_ITEM_GAP))
                    .px(px(theme::metric::MENU_ITEM_PADDING_INLINE))
                    .rounded(px(theme::metric::CONTROL_RADIUS))
                    .text_size(px(theme::ty().ui.control))
                    .text_color(t.text)
                    .when(highlighted, |d| d.bg(t.selected))
                    .when(!highlighted, |d| d.hover(move |s| s.bg(t.hover)))
                    .cursor(theme::clickable_cursor())
                    .overflow_hidden()
                    .whitespace_nowrap();
                row = match &suggestion.kind {
                    Kind::File { name, folder } => row
                        .child(
                            FileIcon::file(name.clone(), rows_model.icon_theme.clone())
                                .size_px(ICON)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .max_w(relative(0.7))
                                .text_ellipsis()
                                .child(label),
                        )
                        .when(!folder.is_empty(), |d| {
                            d.child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .text_ellipsis()
                                    .text_size(px(theme::ty().ui.caption))
                                    .text_color(t.muted)
                                    .child(folder.clone()),
                            )
                        }),
                    Kind::Heading { level } => row
                        .pl(px(theme::metric::MENU_ITEM_PADDING_INLINE
                            + LEVEL_INDENT * f32::from(level.saturating_sub(1))))
                        .aria_level(usize::from(*level))
                        .child(div().min_w_0().text_ellipsis().child(label)),
                    Kind::Column => row.child(div().min_w_0().text_ellipsis().child(label)),
                };
                row
                    // The caret and the editor's focus stay where they are.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = entity.update(cx, |view, cx| accept(view, Some(index), cx));
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(list)
    .size_full();

    Some(
        SurfaceFrame::menu("md-link-completion")
            .palette(t)
            .debug_selector(|| "md-link-completion".into())
            .absorb_mouse_down()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .p(px(PADDING))
            .child(
                div()
                    .id("md-link-completion-suggestions")
                    .role(Role::ListBox)
                    .aria_label(SharedString::from(localization::t(
                        "editor.linkCompletion.label",
                    )))
                    .size_full()
                    .child(rows),
            )
            .into_any_element(),
    )
}
