use super::*;

fn sample_spec(id: &'static str, billing: ProviderBillingMode) -> ProviderSpec {
    ProviderSpec {
        id: ProviderId::new(id),
        display_name: Cow::Borrowed("Sample Agent"),
        icon_key: Cow::Borrowed(id),
        billing,
        aliases: Cow::Borrowed(&[Cow::Borrowed("legacy-sample"), Cow::Borrowed("SampleEnum")]),
        capabilities: ProviderCapabilities {
            chat: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn provider_registry_resolves_canonical_ids_aliases_and_unknown_ids() {
    register_providers(vec![
        sample_spec("alpha-managed", ProviderBillingMode::ManagedBilled),
        sample_spec("beta-byo", ProviderBillingMode::BringOwn),
    ]);

    assert_eq!(
        provider_billing_mode("alpha-managed"),
        ProviderBillingMode::ManagedBilled
    );
    assert!(is_billed_provider("alpha-managed"));
    assert_eq!(
        provider_billing_mode("beta-byo"),
        ProviderBillingMode::BringOwn
    );
    assert!(!is_billed_provider("beta-byo"));
    assert_eq!(
        resolve_provider_id("SampleEnum"),
        Some(ProviderId::new("alpha-managed"))
    );
    assert_eq!(
        resolve_provider_id_or_keep("removed-provider"),
        ProviderId::new("removed-provider")
    );
    assert!(!is_registered_provider("removed-provider"));
}
