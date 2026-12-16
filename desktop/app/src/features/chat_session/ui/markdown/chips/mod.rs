//! Interactive reference chips and Claude-style minimal Artifact Cards inside
//! Agent Markdown answers, driven by the single-source-of-truth
//! [`crate::agent::contract::session_port::artifact_policy`].
mod cards;

use super::ast::{Inline, plain};
use super::reference::{ReferenceChip, Target, classify_inline_code_path, classify_link};
use super::*;
use crate::agent::contract::session_port::{policy_for_path, policy_for_url};
use crate::theme::visuals;
use crate::ui::components::tooltip;
use gpui_kit::base::h_flex;

enum RowToken {
    Chip(ReferenceChip),
    Separator(String),
}

/// Formats a clear multi-line tooltip for a file or web chip (full path/URL +
/// subtle action hint).
pub(in super::super) fn format_chip_tooltip(full_target: &str, is_web: bool) -> String {
    let hint = if is_web {
        crate::localization::t("agent.chip.openInBrowser")
    } else {
        crate::localization::t("agent.chip.openInPreview")
    };
    format!("{full_target}\n{hint}")
}

/// Resolves the canonical Lucide icon stem via the unified [`ArtifactPolicy`].
fn chip_icon_name(target: &Target) -> &'static str {
    match target {
        Target::File { path, .. } => policy_for_path(path).icon_name,
        Target::Web { url } => policy_for_url(url).icon_name,
        Target::Mailto(_) => "link-2",
    }
}

/// When a paragraph consists purely of file/web reference links (optionally
/// separated by quiet punctuation such as `·`, `,`, `、`, `|`, or spaces):
/// - A single standalone rich artifact file upgrades in-place into its visual
///   or structured preview card (HTML snapshot card, inline image, or
///   Document/Table/Media/Canvas card).
/// - Multi-chip rows, code files, directories, and web links render as crisp
///   interactive GPUI icon+label chips.
pub(in super::super) fn try_render_chip_row(
    inlines: &[Inline],
    size: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let tokens = extract_chip_row(inlines)?;

    // Single standalone rich file link upgrades in-place via `ArtifactPolicy`.
    if tokens.len() == 1
        && let RowToken::Chip(chip) = &tokens[0]
        && let Target::File {
            path: file_path, ..
        } = &chip.target
    {
        let policy = policy_for_path(file_path);
        if policy.upgrades_standalone_block()
            && let Some(card) =
                cards::try_render_standalone_artifact_card(chip, file_path, policy, cx, path)
        {
            return Some(card);
        }
    }

    Some(render_chip_tokens(tokens, size, cx, path))
}

fn render_chip_tokens(
    tokens: Vec<RowToken>,
    size: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let link_ink = if t.dark { t.accent } else { t.accent_text };
    let chip_hover_bg = theme::alpha(t.accent, if t.dark { 0.16 } else { 0.10 });
    let open_file = cx.on_open_file.clone();
    let open_url = cx.on_open_url.clone();

    let mut row = h_flex()
        .debug_selector(|| "agent-markdown-chip-row".into())
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .gap_x(px(visuals::spacing().tight))
        .gap_y(px(visuals::spacing().compact));

    let mut chip_index = 0usize;
    for token in tokens {
        match token {
            RowToken::Separator(sep) => {
                row = row.child(
                    div()
                        .px(px(visuals::spacing().stroke))
                        .text_size(px(size))
                        .line_height(px(size * 1.4))
                        .text_color(a.text_subtle)
                        .child(sep),
                );
            }
            RowToken::Chip(chip) => {
                let id = SharedString::from(format!("{}:{path}:chip:{chip_index}", cx.key));
                let group = SharedString::from(format!("{}:{path}:chip-g:{chip_index}", cx.key));
                chip_index += 1;
                let selector = format!("agent-markdown-chip:{}", chip.label);
                let icon_name = chip_icon_name(&chip.target);
                let label = chip.label.clone();
                let is_web = matches!(chip.target, Target::Web { .. });
                let tip = format_chip_tooltip(&chip.tooltip, is_web);
                let target = chip.target.clone();
                let open_file = open_file.clone();
                let open_url = open_url.clone();

                row = row.child(
                    h_flex()
                        .id(id)
                        .group(group.clone())
                        .debug_selector(move || selector)
                        .items_center()
                        .gap(px(visuals::spacing().label))
                        .px(px(visuals::spacing().tool))
                        .py(px(visuals::spacing().small_mark))
                        .rounded(px(visuals::corners().button))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(chip_hover_bg))
                        .tooltip(tooltip(tip))
                        .on_click(move |_, window, app| {
                            dispatch_target(&target, &open_file, &open_url, window, app);
                        })
                        .child(
                            Icon::new(icon_name)
                                .with_size(px(12.5))
                                .stroke(1.8)
                                .color(link_ink),
                        )
                        .child(
                            div()
                                .text_size(px(size))
                                .line_height(px(size * 1.35))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(link_ink)
                                .group_hover(group, |s| s.underline())
                                .child(label),
                        ),
                );
            }
        }
    }

    row.into_any_element()
}

pub(in super::super) fn dispatch_target(
    target: &Target,
    open_file: &Option<OpenFileCallback>,
    open_url: &Option<OpenUrlCallback>,
    window: &mut Window,
    app: &mut App,
) {
    match target {
        Target::File { path, .. } => {
            if let Some(open) = open_file {
                open(path.clone(), window, app);
            }
        }
        Target::Web { url } => {
            if let Some(open) = open_url {
                open(url.clone(), window, app);
            } else {
                app.open_url(url);
            }
        }
        Target::Mailto(url) => app.open_url(url),
    }
}

fn extract_chip_row(inlines: &[Inline]) -> Option<Vec<RowToken>> {
    let mut tokens = Vec::new();
    let mut chip_count = 0usize;
    for inline in inlines {
        match inline {
            Inline::Link(href, children) => {
                let chip = classify_link(href, &plain(children))?;
                chip_count += 1;
                tokens.push(RowToken::Chip(chip));
            }
            Inline::Code(code) => {
                let chip = classify_inline_code_path(code)?;
                chip_count += 1;
                tokens.push(RowToken::Chip(chip));
            }
            Inline::Strong(children) | Inline::Emphasis(children) => {
                let nested = extract_chip_row(children)?;
                for tok in nested {
                    if matches!(tok, RowToken::Chip(_)) {
                        chip_count += 1;
                    }
                    tokens.push(tok);
                }
            }
            Inline::Text(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if is_chip_separator(trimmed) {
                    tokens.push(RowToken::Separator(trimmed.to_owned()));
                } else {
                    return None;
                }
            }
            Inline::SoftBreak => continue,
            _ => return None,
        }
    }
    if chip_count == 0 {
        return None;
    }
    while matches!(tokens.first(), Some(RowToken::Separator(_))) {
        tokens.remove(0);
    }
    while matches!(tokens.last(), Some(RowToken::Separator(_))) {
        tokens.pop();
    }
    Some(tokens)
}

fn is_chip_separator(s: &str) -> bool {
    s.chars().count() <= 3
        && s.chars().all(|c| {
            matches!(
                c,
                '·' | '•' | '・' | ',' | '、' | '|' | '/' | ';' | '—' | '-' | ' '
            )
        })
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/chat/component/po_app/ui/markdown/chips/mod.rs"]
mod component_tests;
