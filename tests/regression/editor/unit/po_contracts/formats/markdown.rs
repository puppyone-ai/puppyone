use super::*;
#[test]
fn host_metadata_precedes_extensions_and_invalid_metadata_has_no_authority() {
    for (name, explicit, dialect, source) in [
        (
            "notes/example.md",
            Some("openknowledge-mdx"),
            MarkdownDialect::OpenKnowledgeMdx,
            DialectSource::Explicit,
        ),
        (
            "notes/example.mdx",
            Some("puppy-gfm"),
            MarkdownDialect::PuppyGfm,
            DialectSource::Explicit,
        ),
        (
            "notes/example.mdx#section",
            Some("unknown-dialect"),
            MarkdownDialect::OpenKnowledgeMdx,
            DialectSource::Extension,
        ),
        (
            "notes/example.md",
            Some("unknown-dialect"),
            MarkdownDialect::PuppyGfm,
            DialectSource::Fallback,
        ),
        (
            " notes/example.MDX?revision=2 ",
            None,
            MarkdownDialect::OpenKnowledgeMdx,
            DialectSource::Extension,
        ),
        (
            "notes/<Tabs><Tab label='x'>.md",
            None,
            MarkdownDialect::PuppyGfm,
            DialectSource::Fallback,
        ),
    ] {
        assert_eq!(
            MarkdownDialect::resolve(name, explicit.and_then(MarkdownDialect::from_host)),
            DialectResolution { dialect, source }
        );
    }
    for invalid in ["", "OPENKNOWLEDGE-MDX", " puppy-gfm", "null"] {
        assert_eq!(MarkdownDialect::from_host(invalid), None);
    }
}
