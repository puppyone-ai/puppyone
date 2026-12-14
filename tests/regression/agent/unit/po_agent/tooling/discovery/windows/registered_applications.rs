use super::*;
use core::prelude::v1::test;

#[test]
fn parses_localized_default_values_and_expands_registered_paths() {
    let output = "\r\nHKEY_CURRENT_USER\\Software\\Classes\\Applications\\WorkBuddy.exe\\shell\\open\\command\r\n    (Standard)    REG_SZ    \"%LOCALAPPDATA%\\Programs\\WorkBuddy\\WorkBuddy.exe\" \"%1\"\r\n";
    let value = parse_windows_registry_default_value(output.as_bytes()).unwrap();
    let environment = EnvMap::from([(
        "LocalAppData".to_string(),
        "C:\\Users\\a\\AppData\\Local".to_string(),
    )]);
    assert_eq!(
        registered_executable_path(Some(&value), &environment).as_deref(),
        Some("C:\\Users\\a\\AppData\\Local\\Programs\\WorkBuddy\\WorkBuddy.exe")
    );
    let utf16: Vec<u8> = "\u{feff}x    REG_EXPAND_SZ    C:\\A\\b.exe\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(
        parse_windows_registry_default_value(&utf16).as_deref(),
        Some("C:\\A\\b.exe")
    );
    assert_eq!(
        registered_executable_path(Some("relative\\b.exe"), &EnvMap::new()),
        None
    );
}
