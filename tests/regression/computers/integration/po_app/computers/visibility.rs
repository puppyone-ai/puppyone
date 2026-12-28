use super::*;

#[test]
fn visibility_survives_login_but_stays_on_one_profile_account_and_registration() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path();
    let device = Uuid::new_v4().to_string();
    let load = || Visibility::load(profile, "https://cloud", "user-a");
    load().set(&device, true).unwrap();
    assert!(load().hidden(&device.to_uppercase()));
    assert!(!load().hidden(&Uuid::new_v4().to_string()));
    assert!(!Visibility::load(profile, "https://other", "user-a").hidden(&device));
    assert!(!Visibility::load(profile, "https://cloud", "user-b").hidden(&device));
    assert!(!Visibility::load(&profile.join("another"), "https://cloud", "user-a").hidden(&device));
    assert!(load().set("../bad", true).is_err());
    load().set(&device, false).unwrap();
    assert!(!load().hidden(&device));
}
