#[test]
fn only_one_turns_the_build_flag_on() {
    assert!(super::build_flag_on(Some("1")));
    for off in [
        None,
        Some("0"),
        Some("false"),
        Some(""),
        Some("true"),
        Some("11"),
    ] {
        assert!(!super::build_flag_on(off), "{off:?}");
    }
}
