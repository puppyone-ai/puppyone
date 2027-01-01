use super::*;

#[test]
fn windows_preserves_one_canonical_copy_of_profile_and_command_variables() {
    let base = EnvMap::from([
        ("uSerProfile".into(), r"C:\Users\Dev".into()),
        ("APPDATA".into(), r"C:\Users\Dev\AppData\Roaming".into()),
        ("LocalAppData".into(), r"C:\Users\Dev\AppData\Local".into()),
        ("SYSTEMROOT".into(), r"C:\Windows".into()),
        ("SystemDrive".into(), "C:".into()),
        ("cOmSpEc".into(), r"C:\Windows\System32\cmd.exe".into()),
        ("Pathext".into(), ".EXE;.CMD".into()),
        ("Path".into(), r"C:\Tools".into()),
        ("TMP".into(), r"C:\Temp".into()),
        ("Temp".into(), r"C:\Temp".into()),
        ("XDG_CACHE_HOME".into(), "bad\0value".into()),
        ("LANG".into(), "x".repeat(8_193)),
        ("Cursor_Api_Key".into(), "secret".into()),
        ("OPENAI_API_KEY".into(), "secret".into()),
        ("GITHUB_TOKEN".into(), "secret".into()),
        ("NODE_OPTIONS".into(), "secret".into()),
    ]);
    let env = create_probe_environment_for_platform(&base, "win32");
    for key in [
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "SystemRoot",
        "SystemDrive",
        "ComSpec",
        "PATHEXT",
        "PATH",
        "TMP",
        "TEMP",
    ] {
        let (_, value) = base
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .unwrap();
        assert_eq!(env.get(key), Some(value), "{key}");
    }
    assert!(!env.values().any(|value| value == "secret"));
    assert!(!env.contains_key("LANG"));
    assert!(!env.contains_key("XDG_CACHE_HOME"));
    assert!(!env.contains_key("Path"));
    let mut duplicate = base.clone();
    duplicate.insert("PATH".into(), r"C:\New".into());
    assert_eq!(
        create_probe_environment_for_platform(&duplicate, "win32")["PATH"],
        r"C:\New"
    );
    for platform in ["darwin", "linux"] {
        let posix = create_probe_environment_for_platform(&base, platform);
        assert!(!posix.contains_key("USERPROFILE"));
        assert!(!posix.contains_key("PATH"));
    }
}
