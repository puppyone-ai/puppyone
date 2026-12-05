//! Interactive reference chips and standalone artifact preview cards inside
//! Agent Markdown answers, driven by the single-source-of-truth
//! [`crate::agent::contract::session_port::artifact_policy`].
mod cards;
mod structured;

use super::ast::{Inline, plain};
use super::reference::{ReferenceChip, Target, classify_inline_code_path, classify_link};
use super::*;
use crate::agent::contract::session_port::{policy_for_path, policy_for_url};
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
    let a = super::super::agent_theme::AgentTheme::new(&t);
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
        .gap_x(px(4.))
        .gap_y(px(5.));

    let mut chip_index = 0usize;
    for token in tokens {
        match token {
            RowToken::Separator(sep) => {
                row = row.child(
                    div()
                        .px(px(1.))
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
                        .gap(px(6.5))
                        .px(px(7.5))
                        .py(px(2.5))
                        .rounded(px(6.))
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
mod tests {
    use super::super::artifact_card::html_snapshot_request;
    use super::super::{RenderActions, WorkspaceMediaSource, render_with_actions};
    use crate::render_service::html_snapshot::{self, RenderedHtml};
    use crate::ui::appearance::ActiveAppearance;
    use gpui::{
        Bounds, Context, Modifiers, Render, RenderImage, TestAppContext, VisualTestContext, Window,
        div, prelude::*, px, size,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Host {
        markdown: String,
        actions: RenderActions,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = cx.palette();
            div().w(px(640.)).child(render_with_actions(
                &self.markdown,
                palette,
                "chips-policy-test",
                1,
                600.,
                self.actions.clone(),
                window,
                cx,
            ))
        }
    }

    #[gpui::test]
    fn standalone_html_pdf_csv_links_upgrade_to_cards_while_code_stays_chip(
        cx: &mut TestAppContext,
    ) {
        let html_src =
            "<!doctype html><html><head><title>二次加密</title></head><body>Demo</body></html>";
        let csv_src = "name,score\nAlice,98\nBob,84\n";
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        let opened_cb = opened.clone();
        let source = WorkspaceMediaSource::from_loader("ws:chips-policy", move |rel| match rel {
            "demos/double-encryption.html" => Some(html_src.as_bytes().to_vec()),
            "data/sales.csv" => Some(csv_src.as_bytes().to_vec()),
            _ => None,
        });

        let markdown = "\
[打开 HTML 互动演示：二次加密是怎么回事？](./demos/double-encryption.html)

[季度报告](reports/q4.pdf)

[销售数据](data/sales.csv)

[主入口](src/app/mod.rs:42)
"
        .to_owned();

        let actions = RenderActions {
            workspace_root: None,
            media_source: Some(source),
            on_open_file: Some(Rc::new(move |p, _, _| {
                opened_cb.borrow_mut().push(p);
            })),
            on_open_url: None,
        };

        let (_, cx) = cx.add_window_view(|_, _| Host { markdown, actions });
        let palette = cx.read(|app| app.palette());
        let req = html_snapshot_request(html_src, &palette);
        let buf = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 128, 255, 255]));
        let render_img = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
        html_snapshot::seed_ready_for_tests(
            &req,
            RenderedHtml {
                image: render_img,
                width: 800.,
                height: 500.,
            },
        );

        let draw_once = |cx: &mut VisualTestContext| {
            cx.update(|window, app| {
                let _ = window.resize(size(px(680.), px(900.)));
                window.draw(app).clear(app);
            });
            cx.run_until_parked();
        };
        draw_once(cx);
        draw_once(cx);

        let html_card = cx
            .debug_bounds(
                "agent-markdown-html-link-card:打开 HTML 互动演示：二次加密是怎么回事？",
            )
            .expect("standalone .html link must upgrade to visual HTML preview card");
        assert!(
            cx.debug_bounds("agent-markdown-html-link-preview").is_some(),
            "seeded HTML snapshot must render live GPU preview stage inside the link card"
        );
        assert!(
            cx.debug_bounds("agent-markdown-artifact-card:PDF:季度报告")
                .is_some(),
            "standalone .pdf link must upgrade to PDF structured card"
        );
        assert!(
            cx.debug_bounds("agent-markdown-artifact-card:CSV:销售数据")
                .is_some(),
            "standalone .csv link must upgrade to CSV structured card"
        );
        assert!(
            cx.debug_bounds("agent-markdown-chip:主入口").is_some(),
            "code file link must stay a compact chip rather than expanding into a card"
        );

        let _: Bounds<gpui::Pixels> = html_card;
        cx.simulate_click(html_card.center(), Modifiers::none());
        assert_eq!(
            *opened.borrow(),
            vec!["./demos/double-encryption.html".to_owned()]
        );
    }
}
