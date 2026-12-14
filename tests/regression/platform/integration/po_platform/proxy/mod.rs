use super::*;

#[test]
fn answers_are_reused_per_origin() {
    let url = reqwest::Url::parse("https://cache.test:8443/a").unwrap();
    assert_eq!(
        cached(&url, || Some("http://p:1".into())),
        Some("http://p:1".into())
    );
    let again = reqwest::Url::parse("https://cache.test:8443/b").unwrap();
    assert_eq!(cached(&again, || None), Some("http://p:1".into()));
}
