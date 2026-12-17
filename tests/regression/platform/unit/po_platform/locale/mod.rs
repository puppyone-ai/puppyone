use super::*;
use core::prelude::v1::test;

#[test]
fn os_language_probe_returns_well_formed_tags() {
    let tags = detect_system_languages();
    for tag in &tags {
        assert!(!tag.trim().is_empty());
        assert!(!tag.contains('\0'));
    }
    #[cfg(target_os = "windows")]
    assert!(
        !tags.is_empty(),
        "Windows locale probe should report at least one preferred UI language"
    );
}
