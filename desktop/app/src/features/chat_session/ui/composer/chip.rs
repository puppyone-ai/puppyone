//! One editor decoration shared by the launcher and conversation. The token
//! label is still the exact @text for clipboard, editing and submission.
use super::*;
use crate::features::chat_session::computers::token_identity;
use crate::ui::components::{ComputerMark, peer_identity};
use gpui_kit::base::h_flex;
use gpui_kit::component::input::InlineTokenContext;

pub(crate) fn prompt_chip(
    token: &InlineTokenContext,
    a: &AgentTheme,
    status: ReferenceStatus,
    action: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = token.token().id().to_string();
    let raw = token.token().label().to_string();
    let pc = token_identity(&id);
    let label = pc
        .map(|(_, name)| name)
        .unwrap_or_else(|| raw.strip_prefix('@').unwrap_or(&raw));
    let name = bidi_isolate(label);
    let selector = format!("agent-mention:{raw}:{}", status_name(status));
    let can_edit = !token.is_disabled() && !token.is_readonly();
    let action = Rc::new(action);
    let remove = action.clone();
    let tint = if pc.is_some() { a.accent } else { a.text_muted };
    let mut chip = h_flex()
        .id(SharedString::from(format!("draft-mention-{id}")))
        .debug_selector(move || selector)
        .role(Role::Group)
        .aria_label(name.clone())
        .flex_shrink_0()
        .min_w_0()
        .max_w(token.available_width().min(px(248.)))
        .h(token.line_height().min(px(24.)))
        .pl(px(visuals::spacing().compact))
        .pr(px(visuals::spacing().mark))
        .gap(px(visuals::spacing().compact))
        .rounded(px(visuals::corners().button))
        .border_1()
        .border_color(theme::alpha(tint, if pc.is_some() { 0.24 } else { 0.14 }))
        .bg(theme::alpha(
            tint,
            if token.is_selected() {
                visuals::tints().mention_selected
            } else {
                0.12
            },
        ))
        .text_color(a.text)
        .text_size(px(theme::ty().left.content.min(13.)))
        .line_height(px(visuals::lines().dense))
        .font_weight(FontWeight::MEDIUM)
        .when(status == ReferenceStatus::Resolving, |s| s.opacity(0.7));
    if let Some((platform, label)) = pc {
        chip = chip
            .child(ComputerMark::from_identity(&peer_identity(platform, label)).size(16.))
            .when(can_edit, |chip| {
                chip.cursor_pointer()
                    .hover(move |s| s.bg(theme::alpha(tint, 0.2)))
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        action(false, w, cx)
                    })
            });
    } else {
        let sheet = matches!(
            label
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "csv" | "tsv" | "xls" | "xlsx" | "numbers"
        );
        chip = chip.child(
            Icon::new(if sheet { "table-2" } else { "file" })
                .with_size(px(14.))
                .color(if sheet {
                    a.diff_added_text
                } else {
                    a.text_muted
                }),
        );
    }
    let file_selector = format!("agent-mention:{raw}");
    let mut caption = h_flex().min_w_0().debug_selector(move || file_selector);
    if let Some((stem, ext)) = label
        .rsplit_once('.')
        .filter(|(s, e)| pc.is_none() && !s.is_empty() && e.len() <= 8 && !e.is_empty())
    {
        caption = caption
            .child(div().min_w_0().truncate().child(bidi_isolate(stem)))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!(".{}", bidi_isolate(ext))),
            );
    } else {
        caption = caption.child(div().min_w_0().truncate().child(name.clone()));
    }
    let hover = a.row_hover;
    chip.child(caption)
        .when(can_edit, |chip| {
            chip.child(
                div()
                    .id("remove")
                    .debug_selector(move || format!("remove-token:{raw}"))
                    .role(Role::Button)
                    .aria_label(tf("agent.reference.remove", &[("name", Arg::Text(name))]))
                    .size(px(16.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(visuals::corners().chip))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(
                        Icon::new("x")
                            .with_size(px(12.))
                            .stroke(2.)
                            .color(a.text_muted),
                    )
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        remove(true, w, cx)
                    })
                    .test_support(),
            )
        })
        .test_support()
        .into_any_element()
}
