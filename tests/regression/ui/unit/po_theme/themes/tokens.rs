use super::*;

#[test]
fn every_key_is_unique_and_maps_back_from_its_web_name() {
    for (i, key) in STYLE_KEYS.iter().enumerate() {
        assert_eq!(style_index(key), Some(i), "{key} is listed twice");
        let web = css_var(key);
        let back = web.trim_start_matches("--po-").replace('-', ".");
        assert_eq!(&back, key);
        assert!(
            key.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.'),
            "{key}"
        );
    }
}
