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
