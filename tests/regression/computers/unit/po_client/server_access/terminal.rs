use super::*;

#[test]
fn an_agent_pty_never_requests_the_interactive_shell_grant() {
    use super::super::protocol::sign_in_launcher;
    assert_eq!(launcher_capability(SHELL_LAUNCHER), Capability::Shell);
    assert_eq!(launcher_capability("assistant"), Capability::Agent);
    assert_eq!(
        launcher_capability(&sign_in_launcher("assistant")),
        Capability::Agent
    );
}
