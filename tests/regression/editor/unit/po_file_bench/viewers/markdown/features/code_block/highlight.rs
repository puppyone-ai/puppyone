use super::*;
use crate::{file_bench::viewers::markdown::style::MarkdownTheme, typography::Scale};

#[test]
fn supported_languages_highlight_and_others_stay_plain() {
    let colors = MarkdownTheme::resolve(true, Scale::Medium)
        .code_block
        .syntax;
    let js = highlight("const x = \"a\"; // c", "js", &colors);
    assert!(!js.is_empty());
    let keyword = colors.keyword;
    assert!(
        js.iter()
            .any(|(r, s)| *r == (0..5) && s.color == Some(keyword.into())),
        "{js:?}"
    );
    assert!(highlight("fn main() {}", "rust", &colors).is_empty());
    assert!(highlight("x", "", &colors).is_empty());
}
#[test]
fn jsx_and_tsx_fences_keep_syntax_roles_without_a_code_view() {
    for (language, source) in [
        (
            "jsx",
            "// example\nconst view = <button title=\"Go\">{42}</button>;",
        ),
        (
            "tsx",
            "// example\nconst view: number = <button title=\"Go\">{42}</button>;",
        ),
    ] {
        let colors = MarkdownTheme::resolve(true, Scale::Medium)
            .code_block
            .syntax;
        let fenced = highlight(source, language, &colors);
        let mut tokens = vec![
            ("// example", colors.comment),
            ("const", colors.keyword),
            ("button", colors.type_name),
            ("title", colors.property),
            ("\"Go\"", colors.string),
            ("42", colors.constant),
        ];
        if language == "tsx" {
            tokens.push(("number", colors.type_name));
        }
        for (token, color) in tokens {
            for (start, _) in source.match_indices(token) {
                let expected = start..start + token.len();
                assert!(
                    fenced.iter().any(|(range, style)| {
                        range.start <= expected.start
                            && range.end >= expected.end
                            && style.color == Some(color.into())
                    }),
                    "fenced {language} role missing for {token:?}: {fenced:?}"
                );
            }
        }
    }
}
