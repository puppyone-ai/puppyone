//! How a person signs in again to a local Agent's CLI: the command the
//! session menu's sign-in card runs in a terminal tab when the Agent says it
//! needs them to (`cursor-agent login`).

/// The arguments after the Agent's CLI that start its own sign-in, for the
/// local Agents whose CLI has one that needs no further choice; `None` for the
/// others (their sign-in names a provider: the person signs in there, then
/// asks for a check again).
pub(crate) fn sign_in_args(agent_id: &str) -> Option<&'static [&'static str]> {
    Some(match agent_id {
        "cursor" | "codex" => &["login"],
        "claude" | "opencode" => &["auth", "login"],
        _ => return None,
    })
}

#[cfg(test)]
mod unit_tests {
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
}
