//! The `markdown` section: how the Markdown viewer reads a document. Keys
//! are the viewer's roles with dots between words (`heading.color`); a key
//! that ends in `.small` / `.medium` / `.large` is a size at that text scale,
//! and the viewer reads the one of its scale through the field without the
//! suffix (`h1_size`).
//!
//! The rules are what Neutral states as formulas: a theme that sets its own
//! colours gets Markdown colours that follow them.
use super::section::{
    Ref::{Own, Style as S},
    Rule::{self, Mix, Same},
    section,
};
use crate::file::Appearance;

section! {
    /// Everything the Markdown viewer reads, for one theme and appearance.
    Markdown, MarkdownOverrides {
selection_bg: Color = "selection.bg",
        selection_inactive_bg: Color = "selection.inactive.bg",
        surface_background: Color = "surface.background",
        content_color: Color = "content.color",
        content_font: Text = "content.font",
        content_weight: Number = "content.weight",
        content_letter_spacing: Length = "content.letter.spacing",
        content_line_height: Number = "content.line.height",
        source_line_gap: Length = "source.line.gap",
        block_gap: Length = "block.gap",
        block_radius: Length = "block.radius",
        paragraph_gap_before: Length = "paragraph.gap.before",
        paragraph_gap_after: Length = "paragraph.gap.after",
        list_inset: Length = "list.inset",
        list_marker_width: Length = "list.marker.width",
        ordered_marker_suffix_width: Length = "ordered.marker.suffix.width",
        list_marker_gap: Length = "list.marker.gap",
        list_indent_step: Length = "list.indent.step",
        list_item_gap: Length = "list.item.gap",
        heading_gap_before: Length = "heading.gap.before",
        heading_gap_after: Length = "heading.gap.after",
        h1_gap_before: Length = "h1.gap.before",
        h1_gap_after: Length = "h1.gap.after",
        h2_gap_before: Length = "h2.gap.before",
        h2_gap_after: Length = "h2.gap.after",
        h3_gap_before: Length = "h3.gap.before",
        h3_gap_after: Length = "h3.gap.after",
        h4_gap_before: Length = "h4.gap.before",
        h4_gap_after: Length = "h4.gap.after",
        h5_gap_before: Length = "h5.gap.before",
        h5_gap_after: Length = "h5.gap.after",
        h6_gap_before: Length = "h6.gap.before",
        h6_gap_after: Length = "h6.gap.after",
        heading_color: Color = "heading.color",
        heading_weight: Number = "heading.weight",
        heading_line_height: Number = "heading.line.height",
        heading_border_color: Color = "heading.border.color",
        h1_weight: Number = "h1.weight",
        h2_weight: Number = "h2.weight",
        h3_weight: Number = "h3.weight",
        strong_weight: Number = "strong.weight",
        strong_color: Color = "strong.color",
        rule_color: Color = "rule.color",
        link_color: Color = "link.color",
        blockquote_color: Color = "blockquote.color",
        blockquote_border_color: Color = "blockquote.border.color",
        inline_code_background: Color = "inline.code.background",
        inline_code_color: ColorOrInherit = "inline.code.color",
        code_block_background: Color = "code.block.background",
        code_block_color: Color = "code.block.color",
        syntax_keyword: Color = "syntax.keyword",
        syntax_string: Color = "syntax.string",
        syntax_comment: Color = "syntax.comment",
        syntax_constant: Color = "syntax.constant",
        syntax_special: Color = "syntax.special",
        syntax_type: Color = "syntax.type",
        syntax_function: Color = "syntax.function",
        syntax_property: Color = "syntax.property",
        syntax_operator: Color = "syntax.operator",
        syntax_meta: Color = "syntax.meta",
        code_font: Text = "code.font",
        h6_color: Color = "h6.color",
        emphasis_color: Color = "emphasis.color",
        strikethrough_color: Color = "strikethrough.color",
        list_color: Color = "list.color",
        list_marker_color: Color = "list.marker.color",
        list_marker_weight: Number = "list.marker.weight",
        list_marker_numeric_variant: Text = "list.marker.numeric.variant",
        ordered_marker_align: Text = "ordered.marker.align",
        markup_color: Color = "markup.color",
        blockquote_border_width: Length = "blockquote.border.width",
        blockquote_padding_inline: Length = "blockquote.padding.inline",
        inline_code_padding: Edges = "inline.code.padding",
        inline_code_radius: Length = "inline.code.radius",
        code_block_line_height: Length = "code.block.line.height",
        code_block_font_weight: Number = "code.block.font.weight",
        code_block_padding: Edges = "code.block.padding",
        code_block_radius: Length = "code.block.radius",
        code_focus_background: Color = "code.focus.background",
        code_caret_color: Color = "code.caret.color",
        table_font: Text = "table.font",
        table_line_height: Number = "table.line.height",
        table_color: Color = "table.color",
        table_header_color: Color = "table.header.color",
        table_body_color: Color = "table.body.color",
        table_header_weight: Number = "table.header.weight",
        table_background: Color = "table.background",
        table_border: Color = "table.border",
        table_cell_border: Color = "table.cell.border",
        table_header_background: Color = "table.header.background",
        metadata_color: Color = "metadata.color",
        metadata_font: Text = "metadata.font",
        metadata_font_weight: Number = "metadata.font.weight",
        error_color: Color = "error.color",
        media_background: Color = "media.background",
        metadata_line_height: Length = "metadata.line.height",
        code_block_gap_before: Length = "code.block.gap.before",
        code_block_gap_after: Length = "code.block.gap.after",
        table_cell_padding: Edges = "table.cell.padding",
        task_completed_color: Color = "task.completed.color",
        task_completed_decoration_color: Color = "task.completed.decoration.color",
        placeholder_background: Color = "placeholder.background",
        fallback_color: Color = "fallback.color",
        fallback_border: Color = "fallback.border",
        mermaid_background: Color = "mermaid.background",
        mermaid_panel: Color = "mermaid.panel",
        mermaid_text: Color = "mermaid.text",
        mermaid_muted: Color = "mermaid.muted",
        mermaid_accent: Color = "mermaid.accent",
        mermaid_border: Color = "mermaid.border",
        mermaid_success: Color = "mermaid.success",
        mermaid_warning: Color = "mermaid.warning",
        mermaid_danger: Color = "mermaid.danger",
        mermaid_font: Text = "mermaid.font",
        content_size_small: Length = "content.size.small",
        content_size_medium: Length = "content.size.medium",
        content_size_large: Length = "content.size.large",
        h1_size_small: Length = "h1.size.small",
        h1_size_medium: Length = "h1.size.medium",
        h1_size_large: Length = "h1.size.large",
        h2_size_small: Length = "h2.size.small",
        h2_size_medium: Length = "h2.size.medium",
        h2_size_large: Length = "h2.size.large",
        h3_size_small: Length = "h3.size.small",
        h3_size_medium: Length = "h3.size.medium",
        h3_size_large: Length = "h3.size.large",
        h4_size_small: Length = "h4.size.small",
        h4_size_medium: Length = "h4.size.medium",
        h4_size_large: Length = "h4.size.large",
        h5_size_small: Length = "h5.size.small",
        h5_size_medium: Length = "h5.size.medium",
        h5_size_large: Length = "h5.size.large",
        h6_size_small: Length = "h6.size.small",
        h6_size_medium: Length = "h6.size.medium",
        h6_size_large: Length = "h6.size.large",
        inline_code_font_size_small: LengthOrInherit = "inline.code.font.size.small",
        inline_code_font_size_medium: LengthOrInherit = "inline.code.font.size.medium",
        inline_code_font_size_large: LengthOrInherit = "inline.code.font.size.large",
        code_block_font_size_small: Length = "code.block.font.size.small",
        code_block_font_size_medium: Length = "code.block.font.size.medium",
        code_block_font_size_large: Length = "code.block.font.size.large",
        table_font_size_small: Length = "table.font.size.small",
        table_font_size_medium: Length = "table.font.size.medium",
        table_font_size_large: Length = "table.font.size.large",
        metadata_font_size_small: Length = "metadata.font.size.small",
        metadata_font_size_medium: Length = "metadata.font.size.medium",
        metadata_font_size_large: Length = "metadata.font.size.large",
        math_inline_font_size_small: Length = "math.inline.font.size.small",
        math_inline_font_size_medium: Length = "math.inline.font.size.medium",
        math_inline_font_size_large: Length = "math.inline.font.size.large",
        math_block_font_size_small: Length = "math.block.font.size.small",
        math_block_font_size_medium: Length = "math.block.font.size.medium",
        math_block_font_size_large: Length = "math.block.font.size.large",
        mermaid_font_size_small: Length = "mermaid.font.size.small",
        mermaid_font_size_medium: Length = "mermaid.font.size.medium",
        mermaid_font_size_large: Length = "mermaid.font.size.large",
    }
    scaled {
        content_size: Length = [content_size_small, content_size_medium, content_size_large],
        h1_size: Length = [h1_size_small, h1_size_medium, h1_size_large],
        h2_size: Length = [h2_size_small, h2_size_medium, h2_size_large],
        h3_size: Length = [h3_size_small, h3_size_medium, h3_size_large],
        h4_size: Length = [h4_size_small, h4_size_medium, h4_size_large],
        h5_size: Length = [h5_size_small, h5_size_medium, h5_size_large],
        h6_size: Length = [h6_size_small, h6_size_medium, h6_size_large],
        inline_code_font_size: LengthOrInherit = [inline_code_font_size_small, inline_code_font_size_medium, inline_code_font_size_large],
        code_block_font_size: Length = [code_block_font_size_small, code_block_font_size_medium, code_block_font_size_large],
        table_font_size: Length = [table_font_size_small, table_font_size_medium, table_font_size_large],
        metadata_font_size: Length = [metadata_font_size_small, metadata_font_size_medium, metadata_font_size_large],
        math_inline_font_size: Length = [math_inline_font_size_small, math_inline_font_size_medium, math_inline_font_size_large],
        math_block_font_size: Length = [math_block_font_size_small, math_block_font_size_medium, math_block_font_size_large],
        mermaid_font_size: Length = [mermaid_font_size_small, mermaid_font_size_medium, mermaid_font_size_large],
    }
}

/// Rules in both appearances.
const SHARED: &[(&str, Rule)] = &[
    ("selection.bg", Same(S("text.selection.bg"))),
    (
        "selection.inactive.bg",
        Same(S("text.selection.inactive.bg")),
    ),
    ("surface.background", Same(S("surface.editor"))),
    ("h1.gap.before", Same(Own("heading.gap.before"))),
    ("h1.gap.after", Same(Own("heading.gap.after"))),
    ("h2.gap.before", Same(Own("heading.gap.before"))),
    ("h2.gap.after", Same(Own("heading.gap.after"))),
    ("h3.gap.before", Same(Own("heading.gap.before"))),
    ("h3.gap.after", Same(Own("heading.gap.after"))),
    ("h4.gap.before", Same(Own("heading.gap.before"))),
    ("h4.gap.after", Same(Own("heading.gap.after"))),
    ("h5.gap.before", Same(Own("heading.gap.before"))),
    ("h5.gap.after", Same(Own("heading.gap.after"))),
    ("h6.gap.before", Same(Own("heading.gap.before"))),
    ("h6.gap.after", Same(Own("heading.gap.after"))),
    ("heading.color", Same(S("text"))),
    ("strong.color", Same(S("text"))),
    (
        "rule.color",
        Mix(&[(S("divider"), 0.96), (S("text.muted"), 0.04)]),
    ),
    ("link.color", Same(S("accent"))),
    // A muted tone over the page, then 15% of the body text.
    (
        "blockquote.color",
        Mix(&[
            (S("text.muted"), 0.76 * 0.85),
            (Own("surface.background"), 0.24 * 0.85),
            (Own("content.color"), 0.15),
        ]),
    ),
    (
        "blockquote.border.color",
        Mix(&[(S("divider"), 0.76), (Own("surface.background"), 0.24)]),
    ),
    ("code.block.color", Same(Own("blockquote.color"))),
    ("h6.color", Same(S("text.muted"))),
    ("emphasis.color", Same(S("text.muted"))),
    ("strikethrough.color", Same(S("text.subtle"))),
    ("list.color", Same(Own("content.color"))),
    ("list.marker.color", Same(Own("blockquote.color"))),
    ("markup.color", Same(S("text.disabled"))),
    ("code.block.radius", Same(Own("block.radius"))),
    ("code.focus.background", Mix(&[(S("control"), 0.18)])),
    ("code.caret.color", Same(Own("link.color"))),
    ("table.font", Same(Own("content.font"))),
    ("table.color", Same(Own("blockquote.color"))),
    ("table.header.color", Same(Own("table.color"))),
    ("table.body.color", Same(Own("table.color"))),
    ("table.border", Same(S("divider"))),
    ("table.cell.border", Same(Own("table.border"))),
    (
        "table.header.background",
        Mix(&[(S("text"), 0.03), (S("surface.editor"), 0.97)]),
    ),
    ("metadata.color", Same(S("text.subtle"))),
    ("error.color", Same(S("danger"))),
    ("task.completed.color", Same(S("text.subtle"))),
    (
        "task.completed.decoration.color",
        Mix(&[(Own("task.completed.color"), 0.72)]),
    ),
    ("placeholder.background", Mix(&[(S("control"), 0.38)])),
    ("fallback.color", Same(S("text.muted"))),
    ("fallback.border", Mix(&[(S("divider"), 0.86)])),
    ("mermaid.background", Same(Own("surface.background"))),
    ("mermaid.panel", Same(S("panel"))),
    ("mermaid.text", Same(Own("content.color"))),
    ("mermaid.muted", Same(Own("blockquote.color"))),
    ("mermaid.accent", Same(S("accent"))),
    ("mermaid.border", Same(S("divider"))),
    ("mermaid.success", Same(S("success"))),
    ("mermaid.warning", Same(S("warning"))),
    ("mermaid.danger", Same(S("danger"))),
    ("mermaid.font", Same(Own("content.font"))),
    (
        "code.block.font.size.small",
        Same(Own("table.font.size.small")),
    ),
    (
        "code.block.font.size.medium",
        Same(Own("table.font.size.medium")),
    ),
    (
        "code.block.font.size.large",
        Same(Own("table.font.size.large")),
    ),
    (
        "math.inline.font.size.small",
        Same(Own("content.size.small")),
    ),
    (
        "math.inline.font.size.medium",
        Same(Own("content.size.medium")),
    ),
    (
        "math.inline.font.size.large",
        Same(Own("content.size.large")),
    ),
    ("mermaid.font.size.small", Same(Own("content.size.small"))),
    ("mermaid.font.size.medium", Same(Own("content.size.medium"))),
    ("mermaid.font.size.large", Same(Own("content.size.large"))),
];

const LIGHT: &[(&str, Rule)] = &[("content.color", Same(S("text")))];

const DARK: &[(&str, Rule)] = &[(
    "content.color",
    Mix(&[(S("text"), 0.8), (S("text.muted"), 0.2)]),
)];

/// The rule for `key` in `appearance`, if it follows other values.
pub fn rule(key: &str, appearance: Appearance) -> Option<Rule> {
    let own = match appearance {
        Appearance::Light => LIGHT,
        Appearance::Dark => DARK,
    };
    own.iter()
        .chain(SHARED)
        .find(|(k, _)| *k == key)
        .map(|(_, r)| *r)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn every_rule_names_keys_that_exist() {
        let own = |k: &str| Markdown::KEYS.iter().any(|(key, _)| *key == k);
        for (key, rule) in LIGHT.iter().chain(DARK).chain(SHARED) {
            assert!(own(key), "{key}");
            let refs: Vec<_> = match rule {
                Same(r) => vec![*r],
                Mix(parts) => parts.iter().map(|(r, _)| *r).collect(),
            };
            for r in refs {
                match r {
                    S(k) => assert!(crate::tokens::style_index(k).is_some(), "{key}: {k}"),
                    Own(k) => assert!(own(k), "{key}: {k}"),
                }
            }
        }
    }
}
