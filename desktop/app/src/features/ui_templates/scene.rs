pub(crate) fn worker() -> Result<std::process::Command, String> {
    let mut cmd = crate::platform::process::command(worker_path()?);
    crate::platform::process::hide_console_std(&mut cmd);
    Ok(cmd)
}
fn worker_path() -> Result<std::path::PathBuf, String> {
    #[cfg(test)]
    if let Some(path) = std::env::var_os("PO_TEMPLATE_WORKER") {
        return Ok(path.into());
    }
    #[cfg(test)]
    return Err("a test must specify its template worker".into());
    #[cfg(not(test))]
    std::env::current_exe().map_err(|e| e.to_string())
}

use gpui::{prelude::*, *};
use po_ui_templates::ui::{Action, Kind, Shadow, View as ElementView};
use std::rc::Rc;
pub(crate) type ActionHandler = Rc<dyn Fn(Action, &mut Window, &mut App)>;

/// A validated tree may only move provided native elements. Each element is
/// consumed once, so the host never constructs a second editor or PTY.
pub(crate) fn draw(
    root: &ElementView,
    open: Option<(&ActionHandler, Rgba)>,
    mut native: impl FnMut(&Kind) -> Option<AnyElement>,
) -> AnyElement {
    fn node(
        v: &ElementView,
        index: &mut usize,
        open: Option<(&ActionHandler, Rgba)>,
        native: &mut impl FnMut(&Kind) -> Option<AnyElement>,
    ) -> Option<AnyElement> {
        *index += 1;
        let id = *index;
        let s = &v.style;
        let mut d = div()
            .flex()
            .min_w_0()
            .min_h_0()
            .gap(px(s.gap))
            .p(px(s.pad))
            .mb(px(s.mb))
            .rounded_tl(px(s.corners[0]))
            .rounded_tr(px(s.corners[1]))
            .rounded_br(px(s.corners[2]))
            .rounded_bl(px(s.corners[3]));
        if s.flex {
            d = d.flex_1();
        }
        if s.full {
            d = d.size_full();
        }
        if s.centered {
            d = d.w_full().mx_auto();
        }
        if s.wrap {
            d = d.flex_wrap();
        }
        if s.bold {
            d = d.font_weight(FontWeight::BOLD);
        }
        if let Some(size) = s.font {
            d = d.text_size(px(size));
        }
        if let Some(color) = s.ink {
            d = d.text_color(crate::theme::template_color(color));
        }
        if let Some(w) = s.w {
            d = d.w(px(w));
        }
        if let Some(h) = s.h {
            d = d.h(px(h));
        }
        if let Some(w) = s.max_w
            && !matches!(v.kind, Kind::Stream)
        {
            d = d.max_w(px(w));
        }
        if let Some(from) = s.bg {
            d = if let Some(to) = s.gradient {
                d.bg(linear_gradient(
                    135.,
                    linear_color_stop(crate::theme::template_color(from), 0.),
                    linear_color_stop(crate::theme::template_color(to), 1.),
                ))
            } else {
                d.bg(crate::theme::template_color(from))
            };
        }
        if let Some(Shadow(x, y, b, c)) = s.shadow {
            d = d.shadow(po_ui_templates::paint::drop_shadow(
                x,
                y,
                b,
                crate::theme::template_color(c),
            ));
        }
        match &v.kind {
            Kind::Row | Kind::Column => {
                if v.kind == Kind::Column {
                    d = d.flex_col();
                }
                for child in &v.children {
                    if let Some(elem) = node(child, index, open, native) {
                        d = d.child(elem);
                    }
                }
            }
            Kind::Polyline {
                points,
                stroke,
                color,
            } => {
                let points = points.clone();
                let width = *stroke;
                let ink = crate::theme::template_color(*color);
                d = d.overflow_hidden().child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let mut path = PathBuilder::stroke(px(width));
                            for (i, [x, y]) in points.iter().enumerate() {
                                let to = point(
                                    bounds.origin.x + bounds.size.width * *x,
                                    bounds.origin.y + bounds.size.height * *y,
                                );
                                if i == 0 {
                                    path.move_to(to);
                                } else {
                                    path.line_to(to);
                                }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, ink);
                            }
                        },
                    )
                    .size_full(),
                );
            }
            Kind::Text(text) => d = d.truncate().child(text.clone()),
            k => {
                d = d.flex_col().overflow_hidden().child(native(k)?);
            }
        }
        if s.scroll {
            return Some(
                d.id(("template-scroll", id))
                    .overflow_y_scroll()
                    .into_any_element(),
            );
        }
        if let (Some(target), Some((open, accent))) = (v.action, open) {
            let open = open.clone();
            let key = open.clone();
            let mut hit = d
                .id(("template-action", id))
                .tab_index(id as isize)
                .cursor_pointer()
                .debug_selector(move || match target {
                    Action::OpenChat(_) => "template-open-chat".into(),
                    Action::Toggle(_) => "template-toggle".into(),
                })
                .focus(move |s| s.border_1().border_color(accent))
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        key(target, window, cx);
                    }
                });
            if let Some(color) = s.hover {
                hit = hit.hover(move |h| h.bg(crate::theme::template_color(color)));
            }
            return Some(
                hit.on_click(move |_, w, cx| open(target, w, cx))
                    .into_any_element(),
            );
        }
        if id == 1 && open.is_some() {
            return Some(
                d.id("agent-view-template-root")
                    .tab_group()
                    .into_any_element(),
            );
        }
        Some(d.into_any_element())
    }
    node(root, &mut 0, open, &mut native).unwrap_or_else(|| div().into_any_element())
}
