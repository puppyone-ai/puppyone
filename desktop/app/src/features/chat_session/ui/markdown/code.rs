//! Borderless, headerless fenced code block sharing the conversation's single
//! neutral tint (`a.code_surface`), with language-aware syntax highlighting
//! powered by the product's `--po-md-syntax-*` palette, softened for chat. The
//! top-right corner always reads the same way, in one flat quiet style: the
//! meaningful language tag (blank / `text` tags are omitted) and a copy icon.
//! A skin's own code header keeps its Copy pill. `diff` fences tint added /
//! removed lines softly.
use super::highlight::normalize_language_tag;
use super::*;
use crate::file_bench::viewers::code::highlight::SyntaxColors;
use crate::theme::visuals;
use gpui_kit::base::h_flex;

/// Returns the display language when it carries signal; suppresses empty or
/// generic plain-text labels (`text`, `plaintext`, `txt`, `plain`).
fn meaningful_language(raw: &str) -> Option<String> {
    let trimmed = normalize_language_tag(raw);
    if trimmed.is_empty()
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "text" | "plaintext" | "txt" | "plain"
        )
    {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Renders a diff code fence with whisper-soft green/red line washes and
/// syntax-toned hunk/file headers.
#[allow(clippy::too_many_arguments)]
fn diff_body(
    source: &str,
    font: Font,
    code: f32,
    line_height: f32,
    t: Theme,
    a: &super::super::theme::AgentTheme,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let syntax = SyntaxColors::resolve(t.dark, theme::scale());
    let add_bg = theme::alpha(t.success, if t.dark { 0.14 } else { 0.10 });
    let del_bg = theme::alpha(t.danger, if t.dark { 0.14 } else { 0.09 });
    let base_ink = theme::alpha(a.text, 0.88);
    let diff_fade_segments = match cx.reveal.as_deref_mut() {
        Some(reveal) => reveal.sync_block(&format!("{path}:diff"), source, cx.reveal_now_ms, true),
        None => Vec::new(),
    };
    let mut rows = div().min_w_full().w_full().flex().flex_col();
    let mut line_offset = 0usize;
    for (idx, line) in source.split('\n').enumerate() {
        let line_end = line_offset + line.len();
        let line_alpha =
            super::blocks::alpha_for_range(&(line_offset..line_end), &diff_fade_segments);
        line_offset = line_end + 1;
        let (mut bg, mut ink) = if line.starts_with("@@") {
            (None, syntax.meta)
        } else if line.starts_with("+++") || line.starts_with("---") {
            (None, syntax.comment)
        } else if line.starts_with('+') {
            (Some(add_bg), a.diff_added_text)
        } else if line.starts_with('-') {
            (Some(del_bg), a.diff_removed_text)
        } else {
            (None, base_ink)
        };
        if line_alpha < 0.999 {
            ink.a *= line_alpha;
            if let Some(fill) = &mut bg {
                fill.a *= line_alpha;
            }
        }
        cx.order += 1;
        let line_el: AnyElement = if line.is_empty() {
            div().h(px(line_height)).into_any_element()
        } else {
            let mut rich = RichText::plain(
                SharedString::from(format!("{}:{path}:diff:{idx}", cx.key)),
                line.to_owned(),
                font.clone(),
                code,
                line_height,
                ink,
                WhiteSpace::Nowrap,
            )
            .skip_layout_cache(cx.streaming_ephemeral || line_alpha < 0.999)
            .document_order(cx.order)
            .selection_color(t.selection.into());
            if let Some(selection) = cx.selection.clone() {
                rich = rich.with_host(selection, cx.row_index);
            }
            rich.into_any_element()
        };
        rows = rows.child(
            div()
                .w_full()
                .px(px(visuals::components().markdown.code_padding))
                .when_some(bg, |d, fill| d.bg(fill))
                .child(line_el),
        );
    }
    rows.into_any_element()
}

/// Borderless fenced code block with a quiet top-right language tag and copy
/// icon.
pub(super) fn code_block(
    language: &str,
    text: &str,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let copy = text.to_owned();
    use crate::features::ui_templates as parts;
    use po_ui_templates::surface::Slot;
    let code_template = cx.template.and_then(|t| t.find(Slot::CodeBlock));
    let background = code_template
        .and_then(|n| n.paint.background)
        .map(gpui::rgba);
    let outer_fill = background.is_some();
    // An inverted code panel has its own syntax contrast, independent of
    // the application's chrome and the surrounding page.
    let code_dark = background.filter(|bg| bg.a >= 0.85).map_or(t.dark, |bg| {
        0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b < 0.53
    });
    let ink_dark = 0.2126 * a.text.r + 0.7152 * a.text.g + 0.0722 * a.text.b < 0.53;
    let code_ink = if ink_dark != code_dark || background.is_none() {
        a.text
    } else if code_dark {
        gpui::white().into()
    } else {
        gpui::black().into()
    };
    let radius = code_template
        .and_then(|n| n.paint.radius_px())
        .or_else(|| {
            crate::features::ui_templates::official()
                .root(po_ui_templates::surface::Region::Markdown)
                .find(Slot::CodeBlock)
                .and_then(|n| n.paint.radius_px())
        })
        .map_or(0., f32::from);
    let header = code_template.and_then(|n| n.children.first());
    let display_lang = meaningful_language(language);
    let is_diff = display_lang
        .as_deref()
        .is_some_and(|l| l.eq_ignore_ascii_case("diff"));
    let code = theme::ty().right.code;
    let line_height = code * 1.6;
    let font = Font {
        family: theme::mono().into(),
        fallbacks: Some(crate::ui::fonts::fallbacks(
            crate::typography::fonts::Category::Monospace,
        )),
        ..Font::default()
    };

    let body: AnyElement = if text.is_empty() {
        div().h(px(line_height)).into_any_element()
    } else if is_diff {
        let source = if text.as_bytes().contains(&b'\t') {
            std::borrow::Cow::Owned(text.replace('\t', "  "))
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        diff_body(&source, font, code, line_height, t, &a, cx, path)
    } else {
        cx.order += 1;
        let base_ink = theme::alpha(
            code_ink,
            super::super::theme::AgentTheme::PRIMARY_PROSE_ALPHA,
        );
        let prepared = cache::cached_prepared_code(
            text,
            language,
            &font,
            base_ink,
            code_dark,
            cx.streaming_ephemeral,
        );
        let fade_segments = match cx.reveal.as_deref_mut() {
            Some(reveal) => reveal.sync_block(
                &format!("{path}:code"),
                prepared.source.as_ref(),
                cx.reveal_now_ms,
                true,
            ),
            None => Vec::new(),
        };
        let animating_fade = !fade_segments.is_empty();
        let runs = if animating_fade {
            std::sync::Arc::new(super::blocks::apply_alpha_segments_to_runs(
                &prepared.runs,
                &fade_segments,
            ))
        } else {
            prepared.runs
        };
        let style = TextStyleRefinement {
            font_family: Some(font.family.clone()),
            font_fallbacks: font.fallbacks.clone(),
            font_weight: Some(font.weight),
            font_style: Some(font.style),
            font_size: Some(px(code).into()),
            line_height: Some(px(line_height).into()),
            color: Some(base_ink.into()),
            white_space: Some(WhiteSpace::Nowrap),
            ..Default::default()
        };
        let mut rich = RichText::with_shared_runs(
            SharedString::from(format!("{}:{path}:code", cx.key)),
            prepared.source,
            runs,
            prepared.fingerprint,
            style,
        )
        .cache_width(cx.width)
        .skip_layout_cache(cx.streaming_ephemeral || animating_fade)
        .document_order(cx.order)
        .selection_color(t.selection.into());
        if let Some(selection) = cx.selection.clone() {
            rich = rich.with_host(selection, cx.row_index);
        }
        rich.into_any_element()
    };

    let group_name = SharedString::from(format!("{}:{path}:code-group", cx.key));
    let btn_group = SharedString::from(format!("{}:{path}:copy-btn-group", cx.key));
    // A streaming correction can replace the source at the very same path.
    // Unrelated prose deltas should not clear the confirmation, though.
    let copy_key = format!("{}:{path}:copy:{}", cx.key, blake3::hash(text.as_bytes()));
    let local_copied = cx.on_copy.is_none().then(|| {
        cx.window.use_keyed_state(
            SharedString::from(format!("{copy_key}:local-copied")),
            cx.app,
            |_, _| (false, 0u64),
        )
    });
    let copied = cx.copied_key.as_deref() == Some(copy_key.as_str())
        || local_copied.as_ref().is_some_and(|s| s.read(cx.app).0);
    let label: SharedString = crate::localization::t(if copied {
        "agent.message.copied"
    } else {
        "common.action.copy"
    })
    .into();
    let rest_bg = t.panel_raised;
    let hover_bg = theme::mix(t.panel_raised, t.hover, 0.72);
    let active_bg = theme::mix(t.panel_raised, t.hover, 1.0);
    let rest_border = theme::alpha(a.text, if t.dark { 0.14 } else { 0.10 });
    let hover_border = theme::alpha(a.text, if t.dark { 0.24 } else { 0.18 });
    let copied_bg = theme::mix(t.panel_raised, t.success, if t.dark { 0.14 } else { 0.08 });
    let copied_border = theme::alpha(t.success, if t.dark { 0.42 } else { 0.34 });
    let pill_shadow = vec![BoxShadow {
        color: theme::alpha(t.shadow, if t.dark { 0.28 } else { 0.06 }).into(),
        offset: point(px(0.), px(1.)),
        blur_radius: px(3.),
        spread_radius: px(0.),
        inset: false,
    }];
    let icon_el: AnyElement = if copied {
        div()
            .debug_selector(|| "agent-code-copied".into())
            .flex()
            .items_center()
            .child(
                Icon::new("check")
                    .with_size(px(12.))
                    .stroke(2.1)
                    .color(t.success),
            )
            .into_any_element()
    } else {
        Icon::new("copy")
            .with_size(px(12.))
            .stroke(1.8)
            .color(if header.is_some() {
                a.text_muted
            } else {
                a.text_meta
            })
            .group_hover_color(btn_group.clone(), a.text)
            .into_any_element()
    };
    let on_copy = cx.on_copy.clone();
    let copy_key_for_click = copy_key.clone();
    let copy_btn = gpui_kit::base::Button::new(SharedString::from(copy_key))
        .focusable(false)
        .accessibility_label(label.clone())
        .debug_selector(|| "agent-code-copy".into())
        .group(btn_group)
        .cursor(theme::clickable_cursor());
    let copy_btn = if header.is_some() {
        // A skin's code header lays out its own Copy pill.
        copy_btn
            .h(px(24.))
            .px(px(visuals::spacing().normal))
            .gap(px(visuals::spacing().compact))
            .rounded(px(visuals::corners().button))
            .border_1()
            .shadow(pill_shadow)
            .text_size(px((code - 0.5).max(11.)))
            .font_weight(FontWeight::MEDIUM)
            .when(copied, |d| {
                d.bg(copied_bg)
                    .border_color(copied_border)
                    .text_color(t.success)
            })
            .when(!copied, |d| {
                d.bg(rest_bg)
                    .border_color(rest_border)
                    .text_color(a.text_muted)
                    .hover(move |s| s.bg(hover_bg).border_color(hover_border).text_color(a.text))
                    .active(move |s| s.bg(active_bg))
            })
            .when_some(header.and_then(|n| n.find(Slot::Copy)), |d, n| {
                n.paint.apply(d, true)
            })
            .child(icon_el)
            .child(label)
    } else {
        // Natively the copy icon sits flat beside the language tag: no
        // border, shadow or raised fill, only a quiet wash under the pointer.
        let wash = a.row_hover;
        copy_btn
            .size(px(22.))
            .flex_none()
            .rounded(px(visuals::corners().button))
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(wash))
            .child(icon_el)
    };
    let copy_btn = copy_btn
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
            if let Some(cb) = &on_copy {
                cb(copy_key_for_click.clone(), window, cx);
            } else if let Some(state) = &local_copied {
                let epoch = state.update(cx, |s, cx| {
                    s.0 = true;
                    s.1 = s.1.wrapping_add(1);
                    cx.notify();
                    s.1
                });
                let weak = state.downgrade();
                window
                    .spawn(cx, async move |cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1600))
                            .await;
                        let _ = cx.update(|window, cx| {
                            if let Some(entity) = weak.upgrade() {
                                entity.update(cx, |s, cx| {
                                    if s.1 == epoch {
                                        s.0 = false;
                                        cx.notify();
                                    }
                                });
                            }
                            window.refresh();
                        });
                    })
                    .detach();
                window.refresh();
            }
        });

    let mut copy_btn = Some(copy_btn.into_any_element());
    let custom_header = header.map(|row| {
        let items = parts::children(row, |n| match n.slot {
            Slot::Copy => copy_btn.take(),
            Slot::CodeLanguage => display_lang.clone().map(|lang| {
                let selector = format!("agent-code-language:{lang}");
                n.paint
                    .apply(div().debug_selector(move || selector), true)
                    .child(lang)
                    .into_any_element()
            }),
            _ => None,
        });
        parts::group(row).w_full().children(items)
    });
    let lang_el = display_lang.filter(|_| header.is_none()).map(|lang| {
        let selector = format!("agent-code-language:{lang}");
        div()
            .id(SharedString::from(format!("{}:{path}:lang", cx.key)))
            .debug_selector(move || selector)
            .text_size(px((code - 1.).max(11.)))
            .line_height(px(visuals::lines().title))
            .text_color(if outer_fill {
                theme::alpha(code_ink, 0.67)
            } else {
                a.text_meta
            })
            .child(lang)
    });
    // One corner, read the same way on every block: language, then copy.
    let corner = (header.is_none()).then(|| {
        h_flex()
            .absolute()
            .top(px(5.))
            .right(px(6.))
            .gap(px(visuals::spacing().tight))
            .items_center()
            .children(lang_el)
            .children(copy_btn.take())
    });

    let scroll_id = SharedString::from(format!("{}:{path}:code-hscroll", cx.key));
    let scroll_state = cx
        .window
        .use_keyed_state(scroll_id.clone(), cx.app, |_, _| {
            crate::ui::scroll_axis::HorizontalScrollState::new()
        })
        .read(cx.app)
        .clone();
    let offset_x = scroll_state.offset_x();
    let scroll_latch = cx.scroll_latch.clone();
    let on_hscroll = cx.on_horizontal_scroll.clone();
    let scrollbar = crate::ui::scroll_axis::horizontal_scrollbar_overlay(
        SharedString::from(format!("{}:{path}:code-scrollbar", cx.key)),
        scroll_state.clone(),
    );

    // Best-practice vertical flow: NO nested `max_h` vertical scroll trap inside
    // the transcript list. Vertical wheel gestures always stay with the transcript,
    // while wide lines pan smoothly via strict axis-locked horizontal scroll.
    div()
        .group(group_name)
        .relative()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(radius))
        .when(!outer_fill, |el| el.bg(a.code_surface))
        .children(custom_header)
        .child(
            div()
                .id(SharedString::from(format!("{}:{path}:pre", cx.key)))
                .debug_selector(|| "agent-code-scroll".into())
                .relative()
                .w_full()
                .overflow_hidden()
                .child(
                    div().flex().child(
                        div()
                            .debug_selector(|| "agent-code-scroll-content".into())
                            .relative()
                            .left(px(-offset_x))
                            .min_w_full()
                            .flex_none()
                            .when(is_diff, |d| d.py(px(visuals::spacing().normal)))
                            .when(!is_diff, |d| {
                                d.px(px(visuals::components().markdown.code_padding))
                                    .py(px(visuals::spacing().content))
                            })
                            .child(body)
                            .child(crate::ui::scroll_axis::content_width_probe(
                                scroll_state.clone(),
                            )),
                    ),
                )
                .child(crate::ui::scroll_axis::horizontal_wheel_overlay(
                    scroll_state,
                    scroll_latch,
                    move |window, cx| {
                        if let Some(cb) = &on_hscroll {
                            cb(window, cx);
                        } else {
                            window.refresh();
                        }
                    },
                ))
                .children(scrollbar),
        )
        .children(corner)
        .into_any_element()
}
