use po_server_execute::NativeShell;
use po_platform::platform::{paths, process};
use po_workspace::workspace::hosts::exec::{Execution, Run};

#[test]
fn only_a_scoped_command_at_the_owner_home_is_prepared() {
    let home = paths::home_dir();
    for run in [
        Run::Command("echo test".into()),
        Run::Agent("test".into()),
        Run::SignIn("test".into()),
        Run::Shell,
    ] {
        assert_eq!(NativeShell.prepare(&home, &run), Err("not_allowed"));
    }
    let text = "echo test";
    let request = Run::Scoped(text.into());
    assert_eq!(
        NativeShell.prepare(&home.join("other"), &request),
        Err("not_allowed")
    );
    let result = NativeShell.prepare(&home, &request);
    if !process::unprivileged_user() || !home.is_dir() {
        assert_eq!(result, Err("not_allowed"));
        return;
    }
    let prepared = result.unwrap();
    for key in ["SystemRoot", "windir", "COMPUTERNAME"] {
        if let Ok(value) = std::env::var(key) {
            assert!(prepared.env.contains(&(key.to_owned(), value)));
        }
    }
    assert_eq!(
        (prepared.program, prepared.args),
        process::native_shell_command(text).unwrap()
    );
    assert!(
        prepared
            .env
            .iter()
            .all(|(k, _)| !k.starts_with("PUPPYONE_"))
    );
}
