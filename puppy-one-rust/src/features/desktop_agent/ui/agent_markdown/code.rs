//! Borderless, headerless fenced code block sharing the conversation's single
//! neutral tint (`a.code_surface`), with language-aware syntax highlighting
//! powered by the product's `--po-md-syntax-*` palette. Meaningful language
//! tags sit quietly in the top-right corner (blank / `text` tags are omitted)
//! and crossfade to a crisp Copy pill on hover. `diff` fences tint added /
//! removed lines softly.
use super::highlight::normalize_language_tag;
use super::*;
use crate::file_bench::viewers::code::highlight::SyntaxColors;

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
fn diff_body(
    source: &str,
    font: Font,
    code: f32,
    line_height: f32,
    t: Theme,
    a: &super::super::agent_theme::AgentTheme,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let syntax = SyntaxColors::resolve(t.dark, theme::scale());
    let add_bg = theme::alpha(t.success, if t.dark { 0.14 } else { 0.10 });
    let del_bg = theme::alpha(t.danger, if t.dark { 0.14 } else { 0.09 });
    let base_ink = theme::alpha(a.text, 0.88);
    let diff_fade_segments = match cx.reveal.as_deref_mut() {
        Some(reveal) => {
            reveal.sync_block(&format!("{path}:diff"), source, cx.reveal_now_ms, true)
        }
        None => Vec::new(),
    };
    let mut rows = div().w_full().flex().flex_col();
    let mut line_offset = 0usize;
    for (idx, line) in source.split('\n').enumerate() {
        let line_end = line_offset + line.len();
        let line_alpha = super::blocks::alpha_for_range(&(line_offset..line_end), &diff_fade_segments);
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
                .px(px(14.))
                .when_some(bg, |d, fill| d.bg(fill))
                .child(line_el),
        );
    }
    rows.into_any_element()
}

/// Borderless fenced code block with floating top-right language / hover Copy.
pub(super) fn code_block(
    language: &str,
    text: &str,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::agent_theme::AgentTheme::new(&t);
    let copy = text.to_owned();
    let display_lang = meaningful_language(language);
    let is_diff = display_lang
        .as_deref()
        .is_some_and(|l| l.eq_ignore_ascii_case("diff"));
    let code = theme::ty().right.code;
    let line_height = code * 1.6;
    let label: SharedString = crate::localization::t("common.action.copy").into();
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
        let base_ink = theme::alpha(a.text, 0.88);
        let prepared = cache::cached_prepared_code(
            text,
            language,
            &font,
            base_ink,
            t.dark,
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
    let copy_btn =
        gpui_kit::base::Button::new(SharedString::from(format!("{}:{path}:copy", cx.key)))
            .accessibility_label(label.clone())
            .debug_selector(|| "agent-code-copy".into())
            .h(px(22.))
            .px(px(7.))
            .gap(px(4.))
            .rounded(px(6.))
            .bg(t.panel_raised)
            .border_1()
            .border_color(a.border_subtle)
            .text_size(px((code - 0.5).max(11.)))
            .text_color(a.text_muted)
            .cursor(theme::clickable_cursor())
            .opacity(0.)
            .group_hover(group_name.clone(), move |s| s.opacity(1.))
            .hover(move |s| s.bg(t.hover).text_color(a.text))
            .child(
                Icon::new("copy")
                    .with_size(px(11.5))
                    .stroke(1.85)
                    .color(a.text_muted),
            )
            .child(label)
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
            });

    let lang_el = display_lang.map(|lang| {
        let selector = format!("agent-code-language:{lang}");
        div()
            .debug_selector(move || selector)
            .absolute()
            .top(px(7.))
            .right(px(10.))
            .text_size(px((code - 1.).max(11.)))
            .text_color(a.text_subtle)
            .group_hover(group_name.clone(), |s| s.opacity(0.))
            .child(lang)
    });

    div()
        .group(group_name)
        .relative()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(8.))
        .bg(a.code_surface)
        .child(
            div()
                .id(SharedString::from(format!("{}:{path}:pre", cx.key)))
                .max_h(px(360.))
                .overflow_scroll()
                .when(is_diff, |d| d.py(px(8.)))
                .when(!is_diff, |d| d.px(px(14.)).py(px(10.)))
                .child(body),
        )
        .children(lang_el)
        .child(div().absolute().top(px(6.)).right(px(8.)).child(copy_btn))
        .into_any_element()
}
