use super::*;
use core::prelude::v1::test;

/// Every row names how it is asked, and every line is in every language.
#[test]
fn every_line_exists_in_every_language() {
    let source = include_str!("../../../../../../../desktop/app/src/app/cloud_agents_ui/add.rs")
        .to_owned()
        + include_str!("../../../../../../../desktop/app/src/app/editor_start.rs");
    let keys: std::collections::BTreeSet<&str> = source
        .match_indices("\"native.agentsAdd.")
        .map(|(i, _)| {
            let rest = &source[i + 1..];
            &rest[..rest.find('"').unwrap()]
        })
        .filter(|key| key.len() > "native.agentsAdd.".len())
        .collect();
    assert!(keys.len() >= 10);
    for (code, _) in crate::localization::Locale::choices() {
        let locale = crate::localization::Locale { code: code.into() };
        for key in &keys {
            let value = locale.text(key);
            assert_ne!(value, *key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

/// The common Agents are known brands, so the row never stands empty.
#[test]
fn the_common_agents_are_brands() {
    // The brands of Agents PuppyOne runs come from the provider catalog,
    // which the app registers at start; a lone test registers it itself.
    po_provider_catalog::install();
    assert!(COMMON.iter().all(|id| agent_brands::get(id).is_some()));
}
