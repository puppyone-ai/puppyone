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
