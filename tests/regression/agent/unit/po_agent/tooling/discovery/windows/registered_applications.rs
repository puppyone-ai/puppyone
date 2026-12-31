use super::*;

#[test]
fn expands_registered_paths_and_rejects_invalid_default_values() {
    let environment = EnvMap::from([(
        "LocalAppData".to_string(),
        r"C:\Users\测试\AppData\Local".to_string(),
    )]);
    let value = r#""%LOCALAPPDATA%\Programs\WorkBuddy\WorkBuddy.exe" "%1""#;
    assert_eq!(
        registered_executable_path(Some(value), &environment).as_deref(),
        Some(r"C:\Users\测试\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe")
    );
    assert_eq!(
        registered_executable_path(Some(r"C:\Program Files\App\b.exe"), &environment).as_deref(),
        Some(r"C:\Program Files\App\b.exe")
    );
    for value in ["relative\\b.exe", "C:\\b.exe\0extra", "C:\\b.exe\nextra"] {
        assert_eq!(registered_executable_path(Some(value), &environment), None);
    }
}
