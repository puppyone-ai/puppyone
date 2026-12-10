//! The bar and its menus (`.cm-md-selection-toolbar`, `__row`, `__block`,
//! `__divider`, `__menu`, `__swatch`, `__check`): a menu surface of 30px
//! controls placed over the selection's first row, and a 210px choice list
//! beside it opening toward the larger room.
use super::{Cursor, Menu, ROW, bind_toolbar_keys, color_at, run, toggle_menu};
use crate::{
    file_bench::{
        engines::view::EditorView,
        tokens::parse_css_color,
        viewers::markdown::core::interaction::selection_toolbar::{
            self as port, BlockType, InlineAction, Rect, ToolbarAction, ToolbarModel,
        },
    },
    localization::t,
    theme::{self, Theme},
    ui::components::{SurfaceFrame, tooltip},
};
use gpui::{prelude::*, *};

pub(super) struct Input<'a> {
    pub model: &'a ToolbarModel,
    pub menu: Option<Menu>,
    pub cursor: Option<Cursor>,
    pub focus: &'a FocusHandle,
    pub dark: bool,
}

fn inline_icon(action: InlineAction) -> &'static str {
    match action {
        InlineAction::Strong => "icons/md-format-strong.svg",
        InlineAction::Emphasis => "icons/md-format-emphasis.svg",
        InlineAction::Underline => "icons/md-format-underline.svg",
        InlineAction::Strike => "icons/md-format-strike.svg",
        InlineAction::InlineCode => "icons/md-format-inline-code.svg",
        InlineAction::Highlight => "icons/md-format-highlight.svg",
        InlineAction::Link => "icons/md-format-link.svg",
    }
}

/// `blockIcon`: a heading is an H with its level beside it.
fn block_icon(kind: BlockType, color: Rgba) -> AnyElement {
    let path = match kind {
        BlockType::Paragraph => "icons/md-block-paragraph.svg",
        BlockType::Heading(_) => "icons/md-block-heading.svg",
        BlockType::Quote => "icons/md-block-quote.svg",
        BlockType::BulletList => "icons/md-block-bullet-list.svg",
        BlockType::OrderedList => "icons/md-block-ordered-list.svg",
        BlockType::TaskList => "icons/md-block-task-list.svg",
    };
    let icon = svg()
        .path(path)
        .size(px(port::ICON))
        .flex_shrink_0()
        .text_color(color);
    match kind {
        BlockType::Heading(level) => div()
            .relative()
            .size(px(port::ICON))
            .flex_shrink_0()
            .child(icon)
            .child(
                div()
                    .absolute()
                    .left(px(port::ICON * 16. / 24.))
                    .bottom(px(-1.))
                    .text_size(px(port::ICON / 2.))
                    .line_height(px(port::ICON / 2.))
                    .text_color(color)
                    .child(level.to_string()),
            )
            .into_any_element(),
        _ => icon.into_any_element(),
    }
}

/// The selection's first visible row, in the editor's coordinates.
fn anchor(view: &EditorView, pane: Rect) -> Option<Rect> {
    let layout = view.layout()?;
    let origin = layout.bounds.origin;
    let rects: Vec<Rect> = layout
        .range_boxes(view.state().selection.as_range())
        .into_iter()
        .map(|b| Rect {
            left: f32::from(b.origin.x - origin.x),
            right: f32::from(b.origin.x + b.size.width - origin.x),
            top: f32::from(b.origin.y - origin.y),
            bottom: f32::from(b.origin.y + b.size.height - origin.y),
        })
        .filter(|r| {
            r.right > r.left
                && r.bottom > pane.top
                && r.top < pane.bottom
                && r.right > pane.left
                && r.left < pane.right
        })
        .collect();
    let first = *rects.first()?;
    let row = rects.iter().filter(|r| (r.top - first.top).abs() < 3.);
    let (left, right) = row.fold((f32::MAX, f32::MIN), |(l, r), b| {
        (l.min(b.left), r.max(b.right))
    });
    Some(Rect {
        left: left.max(pane.left),
        right: right.min(pane.right),
        ..first
    })
}

fn text_width(text: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let mut font = window.text_style().font();
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
    f32::from(line.width)
}

/// A 30px control: hover fill, pressed accent, keyboard focus ring.
fn control(
    id: impl Into<ElementId>,
    t: Theme,
    pressed: bool,
    enabled: bool,
    focused: bool,
) -> Stateful<Div> {
    let pressed_fill = theme::alpha(t.accent, 0.12);
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(port::CONTROL))
        .min_w(px(port::CONTROL))
        .p(px(5.))
        .rounded(px(port::CONTROL_RADIUS))
        .text_color(if pressed { t.accent } else { t.text })
        .when(pressed, |d| d.bg(pressed_fill))
        .when(focused, |d| d.border_2().border_color(t.accent))
        .when(!enabled, |d| d.opacity(0.35))
        .when(enabled, |d| {
            d.cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(if pressed { pressed_fill } else { t.hover }))
        })
        // The selection and the editor's focus stay where they are.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub(super) fn toolbar(
    input: Input<'_>,
    view: &EditorView,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> Option<Vec<AnyElement>> {
    let Input {
        model,
        menu,
        cursor,
        focus,
        dark,
    } = input;
    let t = Theme::new(dark);
    let size = view.layout()?.bounds.size;
    let pane = Rect {
        left: 0.,
        right: f32::from(size.width),
        top: 0.,
        bottom: f32::from(size.height),
    };
    let anchor = anchor(view, pane)?;
    let caption = t_owned(&port::block_label(model.block));
    let ui = theme::ty().ui.caption;
    let block_width = (2. * 7.
        + 2. * port::ICON
        + 2. * 12.
        + text_width(&caption, ui, FontWeight::MEDIUM, window))
    .max(port::BLOCK_MIN_WIDTH);
    let row_width = block_width
        + 1.
        + 2. * port::DIVIDER_MARGIN
        + ROW as f32 * port::GAP
        + InlineAction::ALL.len() as f32 * port::CONTROL;
    let width = (row_width + 2. * (port::PADDING + 1.)).min(pane.right - pane.left - 12.);
    let height = port::HEIGHT;
    if width <= 0. || pane.bottom - pane.top < height + 12. {
        return None;
    }
    let (left, top) = port::place(anchor, pane, width, height);
    let entity = cx.entity().downgrade();

    let focused = |c: Cursor| cursor == Some(c);
    let block_entity = entity.clone();
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(port::GAP))
        .overflow_hidden()
        .child(
            control(
                "md-selection-toolbar-block",
                t,
                false,
                true,
                focused(Cursor::Row(0)),
            )
            .debug_selector(|| "md-selection-toolbar-block".into())
            .min_w(px(port::BLOCK_MIN_WIDTH))
            .px(px(7.))
            .gap(px(12.))
            .justify_between()
            .font_weight(FontWeight::MEDIUM)
            .tooltip(tooltip(caption.clone()))
            .child(block_icon(model.block, t.text))
            .child(div().flex_1().whitespace_nowrap().child(caption))
            .child(
                svg()
                    .path("icons/chevron-down.svg")
                    .size(px(port::ICON))
                    .flex_shrink_0()
                    .text_color(t.muted),
            )
            .on_click(move |_, _, cx| {
                let _ =
                    block_entity.update(cx, |view, cx| toggle_menu(view, Menu::Block, false, cx));
            }),
        )
        .child(
            div()
                .w(px(1.))
                .h(px(port::ICON))
                .mx(px(port::DIVIDER_MARGIN))
                .flex_shrink_0()
                .bg(t.divider),
        );
    for (i, action) in InlineAction::ALL.into_iter().enumerate() {
        let enabled = model.enabled(action);
        let pressed = model.pressed(action);
        let entity = entity.clone();
        let label = t_owned(action.label());
        row = row.child(
            control(
                ("md-selection-toolbar-control", i),
                t,
                pressed,
                enabled,
                focused(Cursor::Row(i + 1)),
            )
            .debug_selector(move || format!("md-selection-toolbar:{}", action.id()))
            .tooltip(tooltip(label))
            .child(
                svg()
                    .path(inline_icon(action))
                    .size(px(port::ICON))
                    .text_color(if pressed { t.accent } else { t.text }),
            )
            .when(enabled, |d| {
                d.on_click(move |_, window, cx| {
                    let _ = entity.update(cx, |view, cx| {
                        if action == InlineAction::Highlight {
                            toggle_menu(view, Menu::Highlight, false, cx);
                        } else {
                            run(view, ToolbarAction::Inline(action), window, cx);
                        }
                    });
                })
            }),
        );
    }
    let bar = div()
        .id("md-selection-toolbar-host")
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .track_focus(focus)
        .key_context(super::KEY_CONTEXT)
        .child(
            SurfaceFrame::menu("md-selection-toolbar")
                .palette(t)
                .radius(port::RADIUS)
                .debug_selector(|| "md-selection-toolbar".into())
                .absorb_mouse_down()
                .size_full()
                .p(px(port::PADDING))
                .text_size(px(ui))
                .text_color(t.text)
                .child(row),
        );
    let bar = bind_toolbar_keys(bar, entity.clone());
    let mut out = vec![bar.into_any_element()];
    if let Some(menu) = menu {
        out.push(choices(
            menu,
            model,
            cursor,
            t,
            (left, top, width, height),
            pane,
            entity,
        ));
    }
    Some(out)
}

fn t_owned(key: &str) -> SharedString {
    SharedString::from(t(key))
}

/// A choice menu under (or over) the bar: block menus from its start, the
/// highlight menu from its end.
fn choices(
    menu: Menu,
    model: &ToolbarModel,
    cursor: Option<Cursor>,
    t: Theme,
    (left, top, width, height): (f32, f32, f32, f32),
    pane: Rect,
    entity: WeakEntity<EditorView>,
) -> AnyElement {
    let (below, max_height) = port::menu_placement(pane, top, height);
    let menu_width = port::MENU_WIDTH.min(width);
    let x = match menu {
        Menu::Block => left,
        Menu::Highlight => left + width - menu_width,
    };
    let count = super::menu_len(menu);
    let rows_height = count as f32 * (port::MENU_ROW + port::GAP) + 2. * (port::PADDING + 1.);
    let menu_height = rows_height.min(max_height);
    let y = if below {
        top + height + port::MENU_GAP
    } else {
        top - port::MENU_GAP - menu_height
    };
    let checked = |i: usize| match menu {
        Menu::Block => model.block == BlockType::ALL[i],
        Menu::Highlight => model.checked_color() == Some(color_at(i)),
    };
    let mut list = div()
        .id("md-selection-toolbar-choices")
        .flex()
        .flex_col()
        .gap(px(port::GAP))
        .size_full()
        .overflow_y_scroll();
    for i in 0..count {
        let (label, leading): (SharedString, AnyElement) = match menu {
            Menu::Block => {
                let kind = BlockType::ALL[i];
                (t_owned(&port::block_label(kind)), block_icon(kind, t.text))
            }
            Menu::Highlight => {
                let color = color_at(i);
                let swatch = color.and_then(|c| parse_css_color(c.hex()));
                (
                    t_owned(&port::color_label(color)),
                    match swatch {
                        Some(fill) => div()
                            .size(px(16.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_1()
                            .border_color(theme::alpha(t.text, 0.2))
                            .bg(fill)
                            .into_any_element(),
                        None => div().size(px(16.)).flex_shrink_0().into_any_element(),
                    },
                )
            }
        };
        let on = checked(i);
        let entity = entity.clone();
        list = list.child(
            div()
                .id(("md-selection-toolbar-choice", i))
                .debug_selector(move || format!("md-selection-toolbar-choice:{i}"))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(10.))
                .min_h(px(port::MENU_ROW))
                .px(px(8.))
                .py(px(7.))
                .rounded(px(port::CONTROL_RADIUS))
                .cursor(theme::clickable_cursor())
                .hover(|s| s.bg(t.hover))
                .when(cursor == Some(Cursor::Menu(i)), |d| {
                    d.border_2().border_color(t.accent)
                })
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(leading)
                .child(div().flex_1().child(label))
                .child(
                    svg()
                        .path("icons/md-menu-check.svg")
                        .size(px(port::ICON))
                        .flex_shrink_0()
                        .text_color(if on { t.text } else { theme::alpha(t.text, 0.) }),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    let action = match menu {
                        Menu::Block => ToolbarAction::Block(BlockType::ALL[i]),
                        Menu::Highlight => ToolbarAction::Highlight(color_at(i)),
                    };
                    let _ = entity.update(cx, |view, cx| run(view, action, window, cx));
                }),
        );
    }
    SurfaceFrame::menu("md-selection-toolbar-menu")
        .palette(t)
        .radius(port::CHOICES_RADIUS)
        .debug_selector(|| "md-selection-toolbar-menu".into())
        .absorb_mouse_down()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(menu_width))
        .h(px(menu_height))
        .p(px(port::PADDING))
        .text_size(px(theme::ty().ui.caption))
        .text_color(t.text)
        .child(list)
        .into_any_element()
}
