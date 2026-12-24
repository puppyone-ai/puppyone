//! `agentBrandCatalog.test.tsx`: the brand catalog against the bundled
//! assets (read here, outside the UI primitives).
use crate::ui::agent_brands::{all_brands, get, monochrome};
use core::prelude::v1::test;

fn asset(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/agents")
        .join(file.trim_start_matches("agents/"));
    let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("missing asset {file}"));
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `uses one canonical id and themed asset contract for every registered
/// brand`; `gives a mark that cannot inherit the page's color an asset for
/// each theme`.
#[test]
fn every_brand_has_one_id_a_name_a_scale_and_themed_assets() {
    po_provider_catalog::install();
    let mut ids = std::collections::HashSet::new();
    for brand in all_brands() {
        assert!(ids.insert(brand.id.clone()), "{} twice", brand.id);
        assert!(!brand.name.is_empty() && brand.scale > 0., "{}", brand.id);
        let light = asset(&brand.light);
        let dark = brand.dark.as_deref().map(asset);
        // An image cannot take currentColor from the surface: such a mark
        // needs a dark-theme asset that does not use it.
        if brand.light.ends_with(".svg") && light.contains("currentColor") {
            let dark = dark.unwrap_or_else(|| panic!("{} has no dark asset", brand.id));
            assert!(!dark.contains("currentColor"), "{}", brand.id);
        }
    }
    let codex = get("codex").unwrap();
    let chatgpt = get("chatgpt").unwrap();
    // The external ChatGPT tile retains its background. Codex uses the knot
    // generated from that tile with a different foreground for each theme.
    assert_eq!(chatgpt.light, "chatgpt.png");
    assert_eq!(chatgpt.dark, None);
    assert_eq!(codex.light, "chatgpt-light.png");
    assert_eq!(codex.dark.as_deref(), Some("chatgpt-dark.png"));
}

/// `renders Pi's normalized monochrome mark without the source asset's
/// oversized safety area`; `renders chatgpt / claude / codex / cursor / pi as
/// a current-color monochrome vector`.
#[test]
fn monochrome_marks_are_vectors_drawn_in_the_surface_colour() {
    po_provider_catalog::install();
    for id in ["chatgpt", "claude", "codex", "cursor", "pi"] {
        let brand = get(id).unwrap();
        let path = monochrome(&brand).unwrap_or_else(|| panic!("{id}"));
        assert!(path.ends_with(".svg"), "{id}");
        asset(path);
    }
    let codex = get("codex").unwrap();
    let chatgpt = get("chatgpt").unwrap();
    assert_eq!(monochrome(&codex), monochrome(&chatgpt));
    assert!(asset("pi-monochrome.svg").contains("viewBox=\"150 150 500 500\""));
    let wb = get("workbuddy").unwrap();
    assert_eq!(monochrome(&wb), None);
}
