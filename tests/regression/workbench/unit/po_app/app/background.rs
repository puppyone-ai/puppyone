use core::prelude::v1::test;

#[test]
fn background_defaults_on_for_existing_profiles_and_respects_an_explicit_opt_out() {
    use po_client::application::settings::Preferences;
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(prefs.run_in_background);
    prefs.run_in_background = false;
    let restored: Preferences =
        serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
    assert!(!restored.run_in_background);
}
