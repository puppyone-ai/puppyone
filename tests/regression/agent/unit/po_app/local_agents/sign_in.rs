use super::sign_in_args;

#[test]
fn each_cli_names_its_own_sign_in() {
    assert_eq!(sign_in_args("cursor"), Some(&["login"][..]));
    assert_eq!(sign_in_args("codex"), Some(&["login"][..]));
    assert_eq!(sign_in_args("claude"), Some(&["auth", "login"][..]));
    assert_eq!(sign_in_args("opencode"), Some(&["auth", "login"][..]));
    // Provider-specific sign-ins (and the bundled Agent) have no one command.
    for id in ["pi", "hermes", "workbuddy-china", "puppyone-agent"] {
        assert_eq!(sign_in_args(id), None, "{id}");
    }
}
