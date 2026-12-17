use super::*;

#[test]
fn every_rule_names_keys_that_exist() {
    let own = |k: &str| Markdown::KEYS.iter().any(|(key, _)| *key == k);
    for (key, rule) in LIGHT.iter().chain(DARK).chain(SHARED) {
        assert!(own(key), "{key}");
        let refs: Vec<_> = match rule {
            Same(r) => vec![*r],
            Mix(parts) => parts.iter().map(|(r, _)| *r).collect(),
        };
        for r in refs {
            match r {
                S(k) => assert!(crate::tokens::style_index(k).is_some(), "{key}: {k}"),
                Own(k) => assert!(own(k), "{key}: {k}"),
            }
        }
    }
}
