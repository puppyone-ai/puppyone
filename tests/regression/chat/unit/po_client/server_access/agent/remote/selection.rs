use super::*;

fn catalog(providers: &[(&str, &str)]) -> MachineCapabilities {
    MachineCapabilities::remote_computer(
        providers
            .iter()
            .map(|(id, model)| ProviderCapability {
                id: id.to_string(),
                models: if model.is_empty() {
                    Vec::new()
                } else {
                    vec![model.to_string()]
                },
                ..Default::default()
            })
            .collect(),
    )
}

#[test]
fn preferences_apply_only_to_fresh_verified_catalogs() {
    let caps = catalog(&[("a", ""), ("b", "second")]);
    let fresh = ServerDraft::default();
    for pref in [
        StarterPreference::SoleProvider,
        StarterPreference::PreferModel,
    ] {
        assert_eq!(fresh.clone().reconcile(&caps, true, pref), fresh);
        assert_eq!(
            fresh
                .clone()
                .reconcile(&catalog(&[(" ", "model")]), false, pref),
            fresh
        );
    }
    assert_eq!(
        fresh
            .clone()
            .reconcile(&caps, false, StarterPreference::SoleProvider),
        fresh
    );
    let preferred = fresh.reconcile(&caps, false, StarterPreference::PreferModel);
    let choice = preferred.choice.unwrap();
    assert_eq!(choice.provider, "b");
    assert_eq!(choice.model.as_deref(), Some("second"));
}

#[test]
fn a_disappearing_model_provider_effort_or_mode_requires_a_new_choice() {
    let caps = catalog(&[("only", "model")]);
    for pref in [
        StarterPreference::SoleProvider,
        StarterPreference::PreferModel,
    ] {
        let initial = ServerDraft::default().reconcile(&caps, false, pref);
        assert_eq!(initial.clone().reconcile(&caps, true, pref), initial);
        for field in 0..4 {
            let mut old = initial.clone();
            let choice = old.choice.as_mut().unwrap();
            match field {
                0 => choice.provider = "other".into(),
                1 => choice.model = Some("other".into()),
                2 => choice.effort = Some("other".into()),
                _ => choice.mode = Some("other".into()),
            }
            let invalid = old.reconcile(&caps, false, pref);
            assert!(invalid.needs_selection && invalid.choice.is_none());
            assert_eq!(invalid.clone().reconcile(&caps, false, pref), invalid);
        }
        let replaced = initial.reconcile(&catalog(&[("changed", "model")]), false, pref);
        assert!(replaced.needs_selection && replaced.choice.is_none());
    }
}
