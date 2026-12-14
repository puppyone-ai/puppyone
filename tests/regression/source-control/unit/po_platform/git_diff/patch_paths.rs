use super::*;
#[test]
fn git_c_quoted_paths_decode_utf8_octal_and_control_characters_without_loss() {
    assert_eq!(
        unquote(r#""a/\303\251\t\n\r\a\b\v\f\\\".txt""#),
        "a/é\t\n\r\x07\x08\x0b\x0c\\\".txt"
    );
    for invalid in [
        r#""unterminated"#,
        r#""bad\8""#,
        r#""bad\400""#,
        r#""bad\7""#,
        r#""bad\377""#,
    ] {
        assert_eq!(unquote(invalid), invalid);
    }
    for (value, expected) in [
        ("a/a b/name b/a b/name", ("a b/name", "a b/name")),
        (r#""a/old\nname" b/new name"#, ("old\nname", "new name")),
        (r#"a/old name "b/new\tname""#, ("old name", "new\tname")),
    ] {
        let (before, after) = header(value);
        assert_eq!((before.as_str(), after.as_str()), expected);
    }
}
