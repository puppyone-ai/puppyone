//! Linux preferred UI languages from `LANGUAGE` (colon-separated BCP-47/POSIX
//! list); `LC_ALL` / `LC_MESSAGES` / `LANG` are appended by the shared caller.
pub(super) fn system_languages() -> Vec<String> {
    let Ok(raw) = std::env::var("LANGUAGE") else {
        return Vec::new();
    };
    raw.split(':')
        .map(|part| {
            part.split('.')
                .next()
                .unwrap_or_default()
                .replace('_', "-")
                .trim()
                .to_owned()
        })
        .filter(|tag| !tag.is_empty() && tag != "C" && tag != "POSIX")
        .collect()
}
