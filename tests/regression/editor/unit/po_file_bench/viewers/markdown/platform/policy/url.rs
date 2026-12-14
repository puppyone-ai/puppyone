use super::*;
use core::prelude::v1::test;

/// `markdownUrlPolicy.test.ts`: control characters (raw, entity-encoded
/// or percent-encoded), `javascript:` behind an entity colon,
/// `vbscript:` and `data:` schemes, scheme-relative URLs and credentials
/// are refused; https, relative paths and fragments open, a URL in its
/// canonical form.
#[test]
fn the_url_policy_refuses_obfuscated_and_unsafe_targets() {
    for refused in [
        "java\nscript:alert(1)",
        "java\tscript:alert(1)",
        "java&#10;script:alert(1)",
        "javascript&#58;alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "//evil.example/path",
        "https://example.com/%0aheader",
        "https://user:pass@example.com/path",
    ] {
        assert_eq!(safe_href(refused), None, "{refused:?}");
    }
    for (allowed, opens) in [
        ("https://example.com/a", "https://example.com/a"),
        ("./note.md", "./note.md"),
        ("#section", "#section"),
        ("note.md", "note.md"),
        ("HTTPS://EXAMPLE.COM/a", "https://example.com/a"),
    ] {
        assert_eq!(safe_href(allowed).as_deref(), Some(opens), "{allowed:?}");
    }
}
