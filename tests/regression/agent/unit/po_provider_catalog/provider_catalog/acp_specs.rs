use super::*;
use core::prelude::v1::test;

#[test]
fn builtin_acp_specs_use_forward_slash_asset_paths_that_resolve_on_every_os() {
    let specs = builtin_acp_specs();
    assert!(!specs.is_empty(), "expected at least one bundled ACP agent");
    for spec in &specs {
        let icon = spec.brand.light_asset.as_ref();
        assert!(!icon.is_empty(), "missing icon for {}", spec.id);
        assert!(
            !icon.contains('\\'),
            "bundled ACP asset path must use POSIX '/' separators, got {icon:?}"
        );
        assert!(
            po_contracts::acp_agents::asset(icon).is_some(),
            "bundled ACP icon {icon:?} must resolve in po_contracts::acp_agents::asset"
        );
    }
}

#[test]
fn antigravity_offers_local_chat_and_explicit_login_only() {
    let spec = builtin_acp_specs()
        .into_iter()
        .find(|spec| spec.id.as_str() == "antigravity")
        .unwrap();
    assert!(spec.capabilities.chat && spec.capabilities.local_install);
    assert_eq!(spec.sign_in_args, ["login"]);
    assert!(!spec.capabilities.cloud && !spec.capabilities.terminal);
    assert!(spec.remote_sign_in_args.is_empty());
}

#[test]
fn antigravity_navigation_has_a_separate_solid_mask() {
    let spec = builtin_acp_specs()
        .into_iter()
        .find(|spec| spec.id.as_str() == "antigravity")
        .unwrap();
    let mask = spec.brand.monochrome_svg.as_deref().unwrap();
    assert_ne!(mask, spec.brand.light_asset.as_ref());
    let bytes = po_contracts::acp_agents::asset(mask).unwrap();
    assert_eq!(
        bytes,
        include_bytes!("../../../../../../web/public/icons/agents/acp/antigravity/monochrome.svg")
    );
}
