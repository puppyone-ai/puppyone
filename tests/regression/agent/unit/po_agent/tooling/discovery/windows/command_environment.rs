use super::*;

#[test]
fn persistent_paths_refresh_without_executing_a_shell_or_importing_unrelated_settings() {
    let base = EnvMap::from([
        ("PATH".into(), r"C:\old".into()),
        ("UserProfile".into(), r"C:\Users\Dev".into()),
        ("CUSTOM_SETTING".into(), "preserved".into()),
    ]);
    let read = |key: &str, name: &str| {
        Some(match (key, name) {
            (MACHINE, "Path") => r"C:\Windows\System32".into(),
            (USER, "Path") => r"%USERPROFILE%\bin;%TOOL_HOME%\cli".into(),
            (USER, "TOOL_HOME") => r"C:\新安装".into(),
            (USER, "PATHEXT") => ".EXE;.CMD".into(),
            (_, "USERPROFILE") => return None,
            _ => panic!("unexpected registry read: {key} {name}"),
        })
    };
    let next = persistent_environment(base.clone(), read).unwrap();
    assert_eq!(
        next["PATH"],
        r"C:\Windows\System32;C:\Users\Dev\bin;C:\新安装\cli"
    );
    assert_eq!(next["PATHEXT"], ".EXE;.CMD");
    assert_eq!(next["CUSTOM_SETTING"], "preserved");
    assert!(!next.contains_key("TOOL_HOME"));
    assert!(persistent_environment(base.clone(), |_, _| None).is_err());
    assert!(persistent_environment(base, |_, _| Some("%VAR%".repeat(65))).is_err());
}
