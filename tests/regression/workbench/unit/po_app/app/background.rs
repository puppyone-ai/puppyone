use super::*;
use core::prelude::v1::test;

#[test]
fn an_old_server_needs_no_tunnel_field_and_online_alone_is_idle() {
    let mut status: computers::LocalServerStatus =
        serde_json::from_str(r#"{"state":"online"}"#).unwrap();
    assert_eq!(status_badge(Some(&status), false), Badge::Idle);
    assert_eq!(status_badge(Some(&status), true), Badge::Active);
    status.tunnels = 1;
    assert_eq!(status_badge(Some(&status), false), Badge::Active);
    status.paused = true;
    assert_eq!(status_badge(Some(&status), true), Badge::Paused);
    status.screen_viewing = true;
    assert_eq!(status_badge(Some(&status), true), Badge::Screen);
    assert_eq!(status_badge(None, true), Badge::Warning);
}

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
