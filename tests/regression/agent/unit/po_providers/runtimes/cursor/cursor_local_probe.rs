use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn normalizes_cursor_versions_plus_negative_first_authentication() {
    assert_eq!(
        parse_cursor_local_version("2026.07.09-a3815c0").as_deref(),
        Some("2026.07.09-a3815c0")
    );
    assert_eq!(
        parse_cursor_authentication("Not authenticated. Run cursor-agent login."),
        "signed-out"
    );
    assert_eq!(
        parse_cursor_authentication("Not authenticated: credentials expired."),
        "expired"
    );
    assert_eq!(
        parse_cursor_authentication("Authenticated as local@example.test"),
        "signed-in"
    );
    assert_eq!(
        parse_cursor_authentication("ERROR: SecItemCopyMatching failed -50"),
        "error"
    );
    // Stored tokens the server refuses are not a usable sign-in: Cursor's
    // ACP `authenticate` would open a browser for them.
    assert_eq!(
        parse_cursor_authentication(
            "\u{2713} Login successful!\nLogged in (unable to fetch user details)"
        ),
        "expired"
    );
    assert_eq!(
        parse_cursor_authentication("Partially authenticated (missing refresh token)"),
        "expired"
    );
    assert_eq!(
        parse_cursor_authentication("Logged in (user details not available)"),
        "signed-in"
    );
    assert_eq!(parse_cursor_authentication("Not logged in"), "signed-out");
    assert_eq!(json!(parse_cursor_authentication("")), json!("unknown"));
}
