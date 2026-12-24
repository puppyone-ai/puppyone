//! Inline content flattened into one `RichText` run: emphasis, inline code,
//! and semantic clickable file/web reference chips (Option B link-forward spirit
//! harmonized with our calm editorial palette).
use super::reference::{Target, classify_inline_code_path, classify_link};
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) text: Rgba,
    pub(super) strong: Rgba,
    pub(super) link: Rgba,
}

/// Pure metadata for one inline anchored chip inside a `RichText` paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FlattenedChip {
    pub(super) range: Range<usize>,
    pub(super) icon_name: &'static str,
    pub(super) tooltip: String,
    pub(super) is_web: bool,
}

/// Flattened inline text: content, styled runs, clickable targets, and chip/pill metadata.
#[derive(Default)]
pub(super) struct Flattened {
    pub(super) text: String,
    pub(super) runs: Vec<TextRun>,
    pub(super) links: Vec<(Range<usize>, SharedString)>,
    pub(super) chips: Vec<FlattenedChip>,
    pub(super) code_pills: Vec<Range<usize>>,
    pub(super) math: Vec<(Range<usize>, bool)>,
}

/// Flattens inlines into text, runs, link targets, and inline chip metadata.
/// `body` is the reading typeface: the product sans, or a template's face.
pub(super) fn flatten(
    inlines: &[Inline],
    preserve: bool,
    palette: Palette,
    out: &mut Flattened,
    style: (FontWeight, bool, bool, Option<SharedString>),
    body: &str,
) {
    let (weight, italic, strike, link) = style.clone();
    // The message language's script faces (`lang`) behind the face.
    let font = |family: &str, weight: FontWeight| Font {
        family: family.to_owned().into(),
        weight,
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        fallbacks: Some(if family == crate::theme::mono() {
            crate::ui::fonts::fallbacks(crate::typography::fonts::Category::Monospace)
        } else {
            crate::ui::fonts::chat_sans_fallbacks(family)
        }),
        ..Font::default()
    };
    let push = |out: &mut Flattened, text: &str, f: Font, color: Rgba, bg: Option<Rgba>| {
        if text.is_empty() {
            return;
        }
        let start = out.text.len();
        out.text.push_str(text);
        out.runs.push(TextRun {
            len: text.len(),
            font: f,
            color: color.into(),
            background_color: bg.filter(|c| c.a > 0.).map(Into::into),
            underline: link.as_ref().map(|_| UnderlineStyle {
                thickness: px(1.),
                color: Some(color.into()),
                wavy: false,
            }),
            strikethrough: strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(color.into()),
            }),
        });
        if let Some(url) = &link {
            out.links.push((start..out.text.len(), url.clone()));
        }
    };
    let push_chip = |out: &mut Flattened, chip: &super::reference::ReferenceChip| {
        if chip.label.is_empty() {
            return;
        }
        // A file or page named in a sentence reads as one link: its name in
        // the link ink, at the sentence's own weight, with no icon slot or
        // padding around it (the full path is in its tooltip).
        let start = out.text.len();
        out.text.push_str(&chip.label);
        let end = out.text.len();
        out.runs.push(TextRun {
            len: chip.label.len(),
            font: font(crate::theme::sans(), weight),
            color: palette.link.into(),
            background_color: None,
            underline: None,
            strikethrough: strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(palette.link.into()),
            }),
        });
        out.links.push((
            start..end,
            SharedString::from(chip.target.encode_for_rich_text()),
        ));
        out.chips.push(FlattenedChip {
            range: start..end,
            icon_name: chip.target.icon_name(),
            tooltip: chip.tooltip.clone(),
            is_web: matches!(chip.target, Target::Web { .. }),
        });
    };
    let color = if weight.0 >= 600. {
        palette.strong
    } else {
        palette.text
    };
    for inline in inlines {
        match inline {
            Inline::Text(t) => {
                // CSS collapses a standalone space between styled runs to
                // one space. Dropping it joins inline code to the next word.
                let collapsed;
                let text = if preserve {
                    t.as_str()
                } else {
                    let mut space = false;
                    collapsed = t
                        .chars()
                        .filter_map(|c| {
                            let previous = space;
                            space = c.is_ascii_whitespace();
                            if space {
                                (!previous).then_some(' ')
                            } else {
                                Some(c)
                            }
                        })
                        .collect::<String>();
                    &collapsed
                };
                push(out, text, font(body, weight), color, None)
            }
            // Inline code: upgrade unambiguous file path mentions into clickable
            // inline chips; render ordinary code identifiers as soft rounded pills.
            Inline::Code(code) => {
                if link.is_none()
                    && let Some(chip) = classify_inline_code_path(code)
                {
                    push_chip(out, &chip);
                } else if !code.is_empty() {
                    // Reserve most of Web's 5px inset in the line layout so
                    // the painted pill doesn't crowd adjacent CJK glyphs.
                    // These text-face spacers are omitted on copy.
                    const PAD: &str = "\u{2009}\u{2009}";
                    let start = out.text.len();
                    let pad = font(body, FontWeight::NORMAL);
                    push(out, PAD, pad.clone(), color, None);
                    push(
                        out,
                        code,
                        font(crate::theme::mono(), FontWeight::NORMAL),
                        color,
                        None,
                    );
                    push(out, PAD, pad, color, None);
                    out.code_pills.push(start..out.text.len());
                }
            }
            Inline::Math { raw, display } => {
                let start = out.text.len();
                push(out, raw, font(body, weight), color, None);
                out.math.push((start..out.text.len(), *display));
            }
            Inline::Image { alt, .. } => push(out, alt, font(body, weight), color, None),
            // `<sup>`: the footnote's number, raised.
            Inline::FootnoteRef(number) => {
                let raised: String = number
                    .chars()
                    .map(|c| match c.to_digit(10) {
                        Some(d) => ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][d as usize],
                        None => c,
                    })
                    .collect();
                push(out, &raised, font(body, weight), color, None)
            }
            Inline::SoftBreak => push(
                out,
                if preserve { "\n" } else { " " },
                font(body, weight),
                color,
                None,
            ),
            Inline::HardBreak => push(out, "\n", font(body, weight), color, None),
            Inline::Strong(children) => flatten(
                children,
                preserve,
                palette,
                out,
                (FontWeight::SEMIBOLD, italic, strike, link.clone()),
                body,
            ),
            Inline::Emphasis(children) => flatten(
                children,
                preserve,
                palette,
                out,
                (weight, true, strike, link.clone()),
                body,
            ),
            Inline::Strike(children) => flatten(
                children,
                preserve,
                palette,
                out,
                (weight, italic, true, link.clone()),
                body,
            ),
            Inline::Link(url, children) => {
                if let Some(chip) = classify_link(url, &plain(children)) {
                    push_chip(out, &chip);
                } else {
                    // Unsafe link (e.g. `javascript:`): render children inert with no target.
                    flatten(
                        children,
                        preserve,
                        palette,
                        out,
                        (weight, italic, strike, link.clone()),
                        body,
                    );
                }
            }
        }
    }
}
