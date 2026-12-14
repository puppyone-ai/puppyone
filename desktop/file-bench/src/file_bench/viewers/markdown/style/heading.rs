//! Headings (`.cm-md-heading`, `.cm-md-heading-N` in markdown-content.css).
use crate::file_bench::tokens::Tokens;
use gpui::Rgba;

/// One heading level.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadingLevel {
    /// `--po-md-hN-size`.
    pub size: f32,
    /// `--po-md-hN-weight` (h1–h3) or `--po-md-heading-weight` (h4–h6).
    pub weight: f32,
    /// `--po-md-hN-gap-before` / `-after`, at the heading's size.
    pub gap_before: f32,
    pub gap_after: f32,
    /// `--po-md-heading-color` (`--po-md-h6-color` for h6).
    pub color: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadingStyle {
    pub levels: [HeadingLevel; 6],
    /// `--po-md-heading-line-height`.
    pub line_height: f32,
    /// `--po-md-heading-border-color`: the rule below h1 and h2.
    pub border: Rgba,
}

impl HeadingStyle {
    pub fn resolve(t: &Tokens, size: f32) -> Self {
        let md = &t.md;
        let sizes = [
            md.h1_size, md.h2_size, md.h3_size, md.h4_size, md.h5_size, md.h6_size,
        ];
        let gaps = [
            (md.h1_gap_before, md.h1_gap_after),
            (md.h2_gap_before, md.h2_gap_after),
            (md.h3_gap_before, md.h3_gap_after),
            (md.h4_gap_before, md.h4_gap_after),
            (md.h5_gap_before, md.h5_gap_after),
            (md.h6_gap_before, md.h6_gap_after),
        ];
        let weights = [md.h1_weight, md.h2_weight, md.h3_weight];
        let level = |n: usize| {
            let size = sizes[n - 1].at(size);
            let (before, after) = gaps[n - 1];
            HeadingLevel {
                size,
                weight: if n <= 3 {
                    weights[n - 1]
                } else {
                    t.md.heading_weight
                },
                gap_before: before.at(size),
                gap_after: after.at(size),
                color: if n == 6 {
                    t.md.h6_color
                } else {
                    t.md.heading_color
                },
            }
        };
        Self {
            levels: [level(1), level(2), level(3), level(4), level(5), level(6)],
            line_height: t.md.heading_line_height,
            border: t.md.heading_border_color,
        }
    }

    pub fn level(&self, level: usize) -> &HeadingLevel {
        &self.levels[level.clamp(1, 6) - 1]
    }
}
