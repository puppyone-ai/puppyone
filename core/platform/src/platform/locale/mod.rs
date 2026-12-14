//! Cross-platform OS language discovery and regional formatting (`code-layout.md`).
//!
//! Uses a strict compile-time three-OS `imp` dispatch so every supported
//! platform explicitly implements `system_languages()`. Regional date/time
//! formatting is re-exported from [`super::locale_format`].
use std::sync::OnceLock;

pub use super::locale_format::month_day_time;

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod imp;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
#[path = "unsupported.rs"]
mod imp;

/// Preferred OS languages, most preferred first (BCP 47 tags as reported).
/// `PUPPYONE_LOCALE` overrides the OS choice (for captures and manual checks).
pub fn system_languages() -> &'static [String] {
    static LANGUAGES: OnceLock<Vec<String>> = OnceLock::new();
    LANGUAGES.get_or_init(detect_system_languages)
}

/// Uncached probe for tests and startup initialization.
pub fn detect_system_languages() -> Vec<String> {
    let mut languages = Vec::new();
    if let Ok(tag) = std::env::var("PUPPYONE_LOCALE") {
        let trimmed = tag.trim();
        if !trimmed.is_empty() {
            languages.push(trimmed.to_owned());
        }
    }
    languages.extend(imp::system_languages());
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let tag = value
                .split('.')
                .next()
                .unwrap_or_default()
                .replace('_', "-");
            if !tag.is_empty() && tag != "C" && tag != "POSIX" && !languages.contains(&tag) {
                languages.push(tag);
            }
        }
    }
    languages
}

#[cfg(test)]
mod unit_tests {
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
}
