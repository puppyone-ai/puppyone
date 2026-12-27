//! macOS preferred UI languages via `defaults read -g AppleLanguages`.
pub(super) fn system_languages() -> Vec<String> {
    let Ok(output) = crate::platform::process::command("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .split(['\n', ','])
        .map(|line| line.trim().trim_matches(['(', ')', '"', ' ']).to_owned())
        .filter(|tag| !tag.is_empty())
        .collect()
}
