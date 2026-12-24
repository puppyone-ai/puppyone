//! Export only public presentation metadata. No adapter, credentials or launch policy.
use po_contracts::agent::contract::provider_catalog::ProviderSpec;
use po_provider_catalog::mark_specs;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn mark(spec: &ProviderSpec) -> Value {
    let b = &spec.brand;
    let navigation = |dark| b.navigation_svg(dark).unwrap_or_else(|| b.artwork(dark));
    let launcher = |dark| b.launcher_svg.as_deref().unwrap_or_else(|| b.artwork(dark));
    json!({
        "name": spec.display_name,
        "artwork": [b.artwork(false), b.artwork(true)],
        "brand": { "light": spec.brand_light_asset(), "dark": spec.brand_dark_asset().unwrap_or(spec.brand_light_asset()) },
        "navigation": { "light": navigation(false), "dark": navigation(true),
            "scale": b.navigation_scale(), "extractMask": b.navigation_svg(false).is_none() },
        "launcher": { "light": launcher(false), "dark": launcher(true),
            "template": b.launcher_svg.is_some(), "scale": b.launcher_scale(false),
            "compactScale": b.launcher_scale(true), "radius": b.launcher_radius,
            "opacity": b.launcher_opacity, "backing": b.backing_rgb.map(|rgb| format!("#{rgb:06x}")) },
    })
}

fn main() {
    let specs = mark_specs();
    let mut marks = BTreeMap::new();
    let mut keys = BTreeMap::new();
    for spec in &specs {
        let id = spec.id.as_str();
        assert!(
            marks.insert(id, mark(spec)).is_none(),
            "duplicate provider {id}"
        );
        for key in spec.icon_keys() {
            let key = key.to_ascii_lowercase();
            if let Some(other) = keys.insert(key.clone(), id) {
                assert_eq!(other, id, "ambiguous icon key {key}");
            }
        }
    }
    println!("{}", json!({ "marks": marks, "keys": keys }));
}
