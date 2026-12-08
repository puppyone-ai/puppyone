//! Syntax highlighting for Agent Chat fenced code blocks and tool previews.
//!
//! Architecture:
//! - Shares the product's single 11-role chromatic-aware syntax palette
//!   ([`SyntaxColors::resolve`]) with the native Code Editor and Markdown
//!   Editor so Chat code blocks and File Preview match automatically in both
//!   Light and Dark mode and follow active Sub Themes.
//! - **Tier 1 (Tree-Sitter AST)**: reuses `file_bench::viewers::code::highlight`
//!   for every compiled grammar (`js`/`jsx`, `ts`/`tsx`, `python`,
//!   `bash`/`sh`/`zsh`, `json`, `yaml`, `toml`, `sql`, `html`/`xml`,
//!   `css`/`scss`/`less`).
//! - **Tier 2 (Single-Pass Lexical Scanner)**: reuses
//!   `file_bench::viewers::code::lexical` for major developer languages not
//!   compiled into `gpui-component` (`rust`, `go`, `c`/`cpp`/`objc`/`zig`,
//!   `java`/`kotlin`/`swift`/`csharp`/`dart`/`scala`/`proto`/`graphql`,
//!   `ruby`/`php`/`perl`/`r`/`elixir`, `lua`, `markdown`,
//!   `dockerfile`/`makefile`/`ini`/`env`).
//! - Bounded byte/line budget + thread-local cache so scrolling and hovering
//!   across transcript code blocks cost zero re-parsing.
use crate::file_bench::viewers::code::{
    highlight::{Roles, SyntaxColors, syntax_highlighter},
    language::Language,
    lexical::{LexSpan, clamp_char_boundary, highlight_with_lexer, resolve_lexical_language},
};
use gpui::{Font, FontWeight, Hsla, Rgba, TextRun};
use gpui_kit::component::Rope;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::cache::BoundedLru;

const MAX_HIGHLIGHT_BYTES: usize = 48 * 1024;
const MAX_LINE_BYTES: usize = 4_096;
const MAX_SEGMENTS: usize = 12_000;
const CACHE_CAPACITY: usize = 256;

type CachedSpans = Arc<Vec<LexSpan>>;

thread_local! {
    static HIGHLIGHT_CACHE: RefCell<BoundedLru<u64, CachedSpans>> =
        RefCell::new(BoundedLru::new(CACHE_CAPACITY));
}

/// Normalizes a fenced code info string (e.g. `"rust,no_run"` or `"ts title=foo"`)
/// into its primary lowercase language token.
pub(super) fn normalize_language_tag(raw: &str) -> &str {
    raw.trim()
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | ';'))
        .next()
        .unwrap_or("")
        .trim()
}

/// Infers a syntax language tag from a file path or basename (e.g. `src/main.rs` -> `"rs"`).
pub(crate) fn language_from_path(path: &str) -> Option<&str> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
    let lower_name = name.to_ascii_lowercase();
    if lower_name == "dockerfile" || lower_name.starts_with("dockerfile.") {
        return Some("dockerfile");
    }
    if lower_name == "makefile" || lower_name == "gnumakefile" {
        return Some("makefile");
    }
    if lower_name == ".env" || lower_name.starts_with(".env.") {
        return Some("env");
    }
    let (_, ext) = name.rsplit_once('.')?;
    let ext_lower = ext.to_ascii_lowercase();
    if resolve_treesitter_grammar(&ext_lower).is_some()
        || resolve_lexical_language(&ext_lower).is_some()
    {
        Some(ext)
    } else {
        None
    }
}

/// Detects an unambiguous language from a leading `#!` shebang when a fenced
/// code block omits its info string.
fn language_from_shebang(source: &str) -> Option<&'static str> {
    let first = source.lines().next()?.trim();
    let rest = first.strip_prefix("#!")?.trim();
    let mut parts = rest.split_whitespace();
    let first_bin = parts.next()?;
    let cmd = if first_bin.ends_with("/env") || first_bin == "env" {
        parts.find(|tok| !tok.starts_with('-'))?
    } else {
        first_bin.rsplit('/').next()?
    };
    let lower = cmd.to_ascii_lowercase();
    if lower.starts_with("python") {
        Some("python")
    } else if matches!(lower.as_str(), "bash" | "sh" | "zsh" | "dash" | "ksh") {
        Some("bash")
    } else if matches!(lower.as_str(), "node" | "nodejs" | "deno" | "bun") {
        Some("javascript")
    } else if lower.starts_with("ruby") {
        Some("ruby")
    } else if lower.starts_with("perl") {
        Some("perl")
    } else if lower.starts_with("php") {
        Some("php")
    } else if lower.starts_with("lua") {
        Some("lua")
    } else {
        None
    }
}

/// Produces contiguous GPUI [`TextRun`]s covering `0..source.len()` byte-for-byte
/// with syntax colours for `language`, falling back to `base_ink` for plain text
/// or inputs exceeding the interactive syntax budget.
pub(crate) fn highlight_code_runs(
    source: &str,
    language: &str,
    font: &Font,
    base_ink: Rgba,
    dark: bool,
) -> Vec<TextRun> {
    if source.is_empty() {
        return Vec::new();
    }
    let colors = SyntaxColors::resolve(dark, crate::theme::scale());
    highlight_code_runs_with_colors(source, language, font, base_ink, &colors)
}

pub(super) fn highlight_code_runs_with_colors(
    source: &str,
    language: &str,
    font: &Font,
    base_ink: Rgba,
    colors: &SyntaxColors,
) -> Vec<TextRun> {
    highlight_code_runs_with_colors_mode(source, language, font, base_ink, colors, false)
}

/// Highlights code runs with an `ephemeral` switch: when `true` (an in-flight
/// streaming code block in `tail`), bypasses the global 256-entry
/// `HIGHLIGHT_CACHE` so 60Hz intermediate snapshots never evict settled code
/// blocks from history.
pub(super) fn highlight_code_runs_with_colors_mode(
    source: &str,
    language: &str,
    font: &Font,
    base_ink: Rgba,
    colors: &SyntaxColors,
    ephemeral: bool,
) -> Vec<TextRun> {
    if source.is_empty() {
        return Vec::new();
    }
    let spans = highlight_spans(source, language, colors, ephemeral);
    spans_to_runs(source, &spans, font, base_ink)
}

fn within_budget(source: &str) -> bool {
    source.len() <= MAX_HIGHLIGHT_BYTES
        && source.split('\n').all(|line| line.len() <= MAX_LINE_BYTES)
}

fn cache_key(source: &str, lang: &str, colors: &SyntaxColors) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lang.hash(&mut h);
    source.hash(&mut h);
    // Mix representative theme colours so Light/Dark and Sub Theme switches invalidate cleanly.
    for c in [
        colors.keyword,
        colors.string,
        colors.comment,
        colors.function,
        colors.type_name,
        colors.constant,
    ] {
        c.r.to_bits().hash(&mut h);
        c.g.to_bits().hash(&mut h);
        c.b.to_bits().hash(&mut h);
        c.a.to_bits().hash(&mut h);
    }
    h.finish()
}

fn highlight_spans(
    source: &str,
    raw_language: &str,
    colors: &SyntaxColors,
    ephemeral: bool,
) -> CachedSpans {
    let mut tag = normalize_language_tag(raw_language).to_ascii_lowercase();
    if tag.is_empty()
        && let Some(inferred) = language_from_shebang(source)
    {
        tag = inferred.to_owned();
    }
    if tag.is_empty()
        || matches!(
            tag.as_str(),
            "text" | "plaintext" | "txt" | "plain" | "diff"
        )
        || !within_budget(source)
    {
        return Arc::default();
    }

    let key = cache_key(source, &tag, colors);
    if !ephemeral
        && let Some(hit) = HIGHLIGHT_CACHE.with(|c| c.borrow_mut().get(&key))
    {
        return hit;
    }

    let mut spans = if let Some(grammar) = resolve_treesitter_grammar(&tag) {
        highlight_with_treesitter(source, grammar, colors)
    } else if let Some(lexer_lang) = resolve_lexical_language(&tag) {
        highlight_with_lexer(source, lexer_lang, colors)
    } else {
        Vec::new()
    };

    if spans.len() > MAX_SEGMENTS {
        spans.clear();
    }
    let arc = Arc::new(spans);
    if !ephemeral {
        HIGHLIGHT_CACHE.with(|c| {
            c.borrow_mut().insert(key, arc.clone());
        });
    }
    arc
}

/// Maps fenced language tags onto `file_bench`'s compiled tree-sitter grammars.
fn resolve_treesitter_grammar(tag: &str) -> Option<&'static str> {
    let mapped = match tag {
        "js" | "javascript" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "ts" | "typescript" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "py" | "python" | "python3" | "pyi" => "python",
        "sh" | "bash" | "zsh" | "shell" | "console" => "bash",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "sql" | "postgres" | "postgresql" | "sqlite" | "mysql" => "sql",
        "html" | "htm" | "xml" | "svg" => "html",
        "css" | "scss" | "sass" | "less" => "css",
        other => other,
    };
    Language::resolve(Some(mapped), "").grammar()
}

fn highlight_with_treesitter(
    source: &str,
    grammar: &'static str,
    colors: &SyntaxColors,
) -> Vec<LexSpan> {
    let mut highlighter = syntax_highlighter(grammar);
    highlighter.update(None, &Rope::from(source), None);
    let roles = Roles(colors.clone());
    let keyword_hsla: Hsla = colors.keyword.into();
    let styles = highlighter.styles(&(0..source.len()), &roles);
    styles
        .into_iter()
        .filter_map(|(range, style)| {
            if range.is_empty() {
                return None;
            }
            let color = style.color?;
            let bold = color == keyword_hsla;
            Some(LexSpan { range, color, bold })
        })
        .collect()
}

/// Converts arbitrary (possibly nested or overlapping) highlight spans into
/// guaranteed byte-exact contiguous GPUI [`TextRun`]s covering `0..source.len()`.
///
/// When spans nest (for example an escape sequence or template interpolation
/// inside a string literal), the narrower inner span takes precedence over its
/// enclosing span and the enclosing span resumes immediately afterward. For
/// identical ranges, earlier captures win (matching GPUI Kit's precedence).
fn spans_to_runs(source: &str, spans: &[LexSpan], font: &Font, base_ink: Rgba) -> Vec<TextRun> {
    let len = source.len();
    let base_hsla: Hsla = base_ink.into();
    if spans.is_empty() {
        return vec![TextRun {
            len,
            font: font.clone(),
            color: base_hsla,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
    }

    let mut clean: Vec<(usize, usize, usize, Hsla, bool)> = Vec::with_capacity(spans.len());
    let mut points: Vec<usize> = Vec::with_capacity(spans.len() * 2 + 2);
    points.push(0);
    points.push(len);
    for (order, s) in spans.iter().enumerate() {
        let start = clamp_char_boundary(source, s.range.start.min(len));
        let end = clamp_char_boundary(source, s.range.end.min(len));
        if end > start {
            clean.push((start, end, order, s.color, s.bold));
            points.push(start);
            points.push(end);
        }
    }
    if clean.is_empty() {
        return vec![TextRun {
            len,
            font: font.clone(),
            color: base_hsla,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
    }
    clean.sort_by_key(|&(start, end, order, _, _)| (start, end, order));
    points.sort_unstable();
    points.dedup();

    let mut runs: Vec<TextRun> = Vec::with_capacity(points.len());
    let push_run = |runs: &mut Vec<TextRun>, seg_len: usize, color: Hsla, bold: bool| {
        if seg_len == 0 {
            return;
        }
        let target_weight = if bold {
            FontWeight::MEDIUM
        } else {
            font.weight
        };
        if let Some(last) = runs.last_mut()
            && last.color == color
            && last.font.weight == target_weight
        {
            last.len += seg_len;
            return;
        }
        let mut run_font = font.clone();
        run_font.weight = target_weight;
        runs.push(TextRun {
            len: seg_len,
            font: run_font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    };

    let mut active: Vec<(usize, usize, usize, Hsla, bool)> = Vec::with_capacity(8);
    let mut next_span = 0usize;
    for win in points.windows(2) {
        let seg_start = win[0];
        let seg_end = win[1];
        if seg_end <= seg_start {
            continue;
        }
        active.retain(|&(_, end, _, _, _)| end > seg_start);
        while next_span < clean.len() && clean[next_span].0 <= seg_start {
            let candidate = clean[next_span];
            next_span += 1;
            if candidate.1 > seg_start {
                active.push(candidate);
            }
        }
        let (color, bold) = active
            .iter()
            .min_by_key(|&&(s, e, order, _, _)| (e - s, order))
            .map(|&(_, _, _, color, bold)| (color, bold))
            .unwrap_or((base_hsla, false));
        push_run(&mut runs, seg_end - seg_start, color, bold);
    }
    runs
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::file_bench::viewers::code::highlight::default_chromatic_syntax_colors;
    use crate::typography::Scale;
    use core::prelude::v1::test;

    fn test_font() -> Font {
        Font {
            family: crate::theme::mono().into(),
            ..Font::default()
        }
    }

    fn run_for<'a>(source: &str, runs: &'a [TextRun], needle: &str) -> (&'a TextRun, String) {
        let start = source.find(needle).expect("needle present");
        let end = start + needle.len();
        let mut at = 0usize;
        for run in runs {
            let next = at + run.len;
            if at <= start && next >= end {
                return (run, source[at..next].to_owned());
            }
            at = next;
        }
        panic!("no single run covered {needle:?} in {source:?}");
    }

    #[test]
    fn treesitter_languages_highlight_with_exact_byte_coverage() {
        let colors = SyntaxColors::resolve(true, Scale::Medium);
        let base = Rgba {
            r: 0.9,
            g: 0.9,
            b: 0.9,
            a: 1.,
        };
        let font = test_font();

        // TypeScript + CJK comment
        let ts = "// 中文注释\nconst count: number = 42;\nconsole.log(\"hello\");";
        let runs = highlight_code_runs_with_colors(ts, "ts", &font, base, &colors);
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), ts.len());
        assert_eq!(run_for(ts, &runs, "const").0.color, colors.keyword.into());
        assert_eq!(
            run_for(ts, &runs, "\"hello\"").0.color,
            colors.string.into()
        );
        assert_eq!(
            run_for(ts, &runs, "// 中文注释").0.color,
            colors.comment.into()
        );

        // Python
        let py = "def greet(name: str) -> str:\n    return f\"hi {name}\"";
        let runs = highlight_code_runs_with_colors(py, "python", &font, base, &colors);
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), py.len());
        assert_eq!(run_for(py, &runs, "def").0.color, colors.keyword.into());
        assert_eq!(run_for(py, &runs, "return").0.color, colors.keyword.into());

        // Bash
        let sh = "# list files\ngit ls-files | wc -l";
        let runs = highlight_code_runs_with_colors(sh, "bash", &font, base, &colors);
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), sh.len());
        assert_eq!(
            run_for(sh, &runs, "# list files").0.color,
            colors.comment.into()
        );
    }

    #[test]
    fn lexical_fallback_highlights_rust_go_and_unknown_stays_plain() {
        let colors = SyntaxColors::resolve(false, Scale::Medium);
        let base = Rgba {
            r: 0.1,
            g: 0.1,
            b: 0.1,
            a: 1.,
        };
        let font = test_font();

        let rust = "#[derive(Debug)]\npub fn add<'a>(x: usize) -> Result<String, &'a str> {\n    println!(\"sum = {}\", x + 1); // 注释\n    Ok(String::new())\n}";
        let runs = highlight_code_runs_with_colors(rust, "rust,no_run", &font, base, &colors);
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), rust.len());
        assert_eq!(
            run_for(rust, &runs, "#[derive(Debug)]").0.color,
            colors.meta.into()
        );
        assert_eq!(run_for(rust, &runs, "pub").0.color, colors.keyword.into());
        assert_eq!(run_for(rust, &runs, "fn").0.color, colors.keyword.into());
        assert_eq!(run_for(rust, &runs, "'a").0.color, colors.type_name.into());
        assert_eq!(
            run_for(rust, &runs, "usize").0.color,
            colors.type_name.into()
        );
        assert_eq!(
            run_for(rust, &runs, "Result").0.color,
            colors.type_name.into()
        );
        assert_eq!(
            run_for(rust, &runs, "println!").0.color,
            colors.function.into()
        );
        assert_eq!(
            run_for(rust, &runs, "\"sum = {}\"").0.color,
            colors.string.into()
        );
        assert_eq!(
            run_for(rust, &runs, "// 注释").0.color,
            colors.comment.into()
        );
        assert_eq!(run_for(rust, &runs, "Ok").0.color, colors.constant.into());

        // Plaintext / blank stays a single monochrome run.
        let plain = "just plain output 123";
        let plain_runs = highlight_code_runs_with_colors(plain, "", &font, base, &colors);
        assert_eq!(plain_runs.len(), 1);
        assert_eq!(plain_runs[0].len, plain.len());
        assert_eq!(plain_runs[0].color, base.into());
    }

    #[test]
    fn partial_streaming_code_never_panics_and_preserves_byte_length() {
        let colors = SyntaxColors::resolve(true, Scale::Medium);
        let base = Rgba {
            r: 0.9,
            g: 0.9,
            b: 0.9,
            a: 1.,
        };
        let font = test_font();
        for (lang, snippet) in [
            (
                "rust",
                "pub fn broken(s: &str) { let x = \"unterminated 中文",
            ),
            ("rust", "/* nested /* unclosed comment"),
            ("rust", "let raw = r##\"streaming raw"),
            ("typescript", "export function f(x: Record<string, "),
            ("python", "def f():\n    s = \"unclosed"),
            ("json", "{\"key\": [1, 2, \"uncl"),
        ] {
            let runs = highlight_code_runs_with_colors(snippet, lang, &font, base, &colors);
            assert_eq!(
                runs.iter().map(|r| r.len).sum::<usize>(),
                snippet.len(),
                "exact byte coverage failed for streaming {lang}"
            );
        }
    }

    #[test]
    fn infers_language_from_code_file_paths_and_leaves_plain_files_none() {
        assert_eq!(language_from_path("src/ui/disclosure.rs"), Some("rs"));
        assert_eq!(language_from_path("components/App.tsx"), Some("tsx"));
        assert_eq!(language_from_path("scripts/check.py"), Some("py"));
        assert_eq!(
            language_from_path("deploy/Dockerfile.prod"),
            Some("dockerfile")
        );
        assert_eq!(language_from_path("Makefile"), Some("makefile"));
        assert_eq!(language_from_path(".env.local"), Some("env"));
        assert_eq!(language_from_path("notes.txt"), None);
        assert_eq!(language_from_path("README"), None);
    }

    #[test]
    fn neutral_achromatic_theme_upgrades_to_chromatic_chat_palette() {
        for dark in [true, false] {
            let resolved = SyntaxColors::resolve(dark, Scale::Medium);
            assert!(
                !resolved.is_achromatic(),
                "syntax palette must be chromatic in dark={dark}"
            );
            assert_ne!(resolved.keyword, resolved.string);
            assert_ne!(resolved.keyword, resolved.function);
            assert_ne!(resolved.string, resolved.property);
            assert_ne!(resolved.type_name, resolved.comment);
            let font = test_font();
            let base = if dark {
                Rgba {
                    r: 0.9,
                    g: 0.9,
                    b: 0.9,
                    a: 1.,
                }
            } else {
                Rgba {
                    r: 0.13,
                    g: 0.13,
                    b: 0.13,
                    a: 1.,
                }
            };
            let py = "def greet(name: str):\n    return \"hello\\nworld\"";
            let runs = highlight_code_runs(py, "python", &font, base, dark);
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), py.len());
            assert_eq!(run_for(py, &runs, "def").0.color, resolved.keyword.into());
            assert_eq!(
                run_for(py, &runs, "greet").0.color,
                resolved.function.into()
            );
            assert_eq!(run_for(py, &runs, "\\n").0.color, resolved.special.into());
        }
    }

    #[test]
    fn nested_spans_preserve_inner_escapes_and_resume_outer_string() {
        let colors = default_chromatic_syntax_colors(true);
        let font = test_font();
        let base = Rgba {
            r: 0.9,
            g: 0.9,
            b: 0.9,
            a: 1.,
        };
        let src = "\"hi\\nbye\"";
        let spans = vec![
            LexSpan::new(0..src.len(), colors.string, false),
            LexSpan::new(3..5, colors.special, false),
        ];
        let runs = spans_to_runs(src, &spans, &font, base);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].color, colors.string.into());
        assert_eq!(runs[1].color, colors.special.into());
        assert_eq!(runs[2].color, colors.string.into());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), src.len());
    }

    #[test]
    fn shebang_infers_language_for_untagged_fences_without_false_positives() {
        let colors = default_chromatic_syntax_colors(true);
        let font = test_font();
        let base = Rgba {
            r: 0.9,
            g: 0.9,
            b: 0.9,
            a: 1.,
        };
        let sh = "#!/usr/bin/env bash\necho \"ok\"";
        let runs = highlight_code_runs_with_colors(sh, "", &font, base, &colors);
        assert!(runs.len() > 1, "shebang script should highlight");
        assert_eq!(
            run_for(sh, &runs, "#!/usr/bin/env bash").0.color,
            colors.comment.into()
        );
        let list = ".DS_Store\nArchived/H.md\nHerb.md";
        let list_runs = highlight_code_runs_with_colors(list, "", &font, base, &colors);
        assert_eq!(list_runs.len(), 1);
        assert_eq!(list_runs[0].color, base.into());
    }
}
