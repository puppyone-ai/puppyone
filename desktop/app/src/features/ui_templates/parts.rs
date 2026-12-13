//! Lay out existing GPUI controls. Native owners keep every callback and entity.
//! Missing capabilities produce no placeholder and no extra gap.
use gpui::{prelude::*, *};
use po_ui_templates::surface::{Node, Slot};

pub(crate) fn decorate(node: &Node, element: AnyElement) -> AnyElement {
    if node.paint == Default::default() {
        return element;
    }
    node.paint
        .apply(
            div().flex().min_w_0().items_center().justify_center(),
            node.slot.ink_part(),
        )
        .child(element)
        .into_any_element()
}

pub(crate) fn group(node: &Node) -> Div {
    node.paint.apply(
        div()
            .flex()
            .min_w_0()
            .min_h_0()
            .when(node.slot == Slot::Column, |d| d.flex_col())
            .when(node.slot == Slot::Row, |d| d.flex_row())
            .gap(px(node.gap as f32)),
        false,
    )
}

pub(crate) fn label(node: &Node, value: impl Into<SharedString>) -> AnyElement {
    let el = div().min_w_0().truncate().child(value.into());
    if node.paint == Default::default() {
        el.into_any_element()
    } else {
        node.paint.apply(el, true).into_any_element()
    }
}

/// The caller owns the root (hit target, focus, selection and scroll container).
pub(crate) fn children(
    root: &Node,
    mut take: impl FnMut(&Node) -> Option<AnyElement>,
) -> Vec<AnyElement> {
    fn mount(
        node: &Node,
        take: &mut impl FnMut(&Node) -> Option<AnyElement>,
    ) -> Option<AnyElement> {
        use Slot::*;
        match node.slot {
            Wallpaper => None,
            Text => Some(label(node, node.value.clone())),
            Spacer => Some(div().flex_1().min_w_0().into_any_element()),
            Column | Row => {
                let items: Vec<_> = node
                    .children
                    .iter()
                    .filter_map(|n| mount(n, take))
                    .collect();
                if items.is_empty() {
                    return None;
                }
                let fills = [
                    ActiveSurface,
                    FileViewport,
                    TerminalGrid,
                    Transcript,
                    CardTitle,
                    FileName,
                    ActivityTitle,
                ]
                .into_iter()
                .any(|slot| node.find(slot).is_some());
                Some(
                    group(node)
                        .when(fills, |d| d.flex_1())
                        .children(items)
                        .into_any_element(),
                )
            }
            _ => take(node),
        }
    }
    root.children
        .iter()
        .filter_map(|n| mount(n, &mut take))
        .collect()
}

/// Keep native viewports bounded even inside a horizontal split.
pub(crate) fn viewport(n: &Node, body: AnyElement) -> AnyElement {
    n.paint
        .apply(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden(),
            false,
        )
        .child(body)
        .into_any_element()
}
