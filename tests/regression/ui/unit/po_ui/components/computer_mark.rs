use super::{
    BANNER_COLOR_NONE, COMPUTER_COLORS, ComputerBanner, ComputerIdentity, ComputerShape,
    ShapeLayer, build_shape_layers,
};
use crate::theme;
use crate::workspace::cloud::livery::{LiveryFamily, resolve_machine_livery};
use gpui::{Point, point, px};
use std::collections::HashSet;

#[test]
fn cloud_defaults_assign_distinct_shapes_and_colors() {
    let mut used_shapes = HashSet::new();
    let mut used_colors = HashSet::new();
    let local = ComputerIdentity::local_default();
    used_shapes.insert(local.shape);
    used_colors.insert(local.color);

    let first = ComputerIdentity::cloud_default(0, &used_shapes, &used_colors);
    assert_eq!(first.shape, ComputerShape::IMacG3);
    assert_eq!(first.color, COMPUTER_COLORS[1]);
    used_shapes.insert(first.shape);
    used_colors.insert(first.color);

    let second = ComputerIdentity::cloud_default(1, &used_shapes, &used_colors);
    assert_eq!(second.shape, ComputerShape::NextCube);
    assert_eq!(second.color, COMPUTER_COLORS[2]);
    assert_ne!(first.shape, second.shape);
    assert_ne!(first.color, second.color);
}

#[test]
fn banner_defaults_to_per_computer_livery_on_cloud_and_neutral_on_local() {
    let mut local = ComputerIdentity::local_default();
    assert_eq!(
        local.resolved_banner("local", false),
        ComputerBanner::Neutral
    );

    // Explicit livery works on local too.
    local.set_banner(ComputerBanner::Livery {
        family: LiveryFamily::Stars,
        seed: 4242,
    });
    assert_eq!(
        local.resolved_banner("local", false),
        ComputerBanner::Livery {
            family: LiveryFamily::Stars,
            seed: 4242,
        }
    );

    // Explicit color & neutral overrides work on any computer.
    local.set_banner(ComputerBanner::Color {
        color: COMPUTER_COLORS[3],
    });
    assert_eq!(
        local.resolved_banner("local", false),
        ComputerBanner::Color {
            color: COMPUTER_COLORS[3],
        }
    );
    local.set_banner(ComputerBanner::Neutral);
    assert_eq!(
        local.resolved_banner("local", false),
        ComputerBanner::Neutral
    );

    // Cloud computers default to their own deterministic per-computer livery.
    let cloud = ComputerIdentity::cloud_default(0, &HashSet::new(), &HashSet::new());
    let expected_a = resolve_machine_livery("project-a", None, None);
    let expected_b = resolve_machine_livery("project-b", None, None);
    assert_eq!(
        cloud.resolved_banner("project-a", true),
        ComputerBanner::Livery {
            family: expected_a.family,
            seed: expected_a.seed,
        }
    );
    assert_ne!(
        cloud.resolved_banner("project-a", true),
        cloud.resolved_banner("project-b", true),
        "distinct cloud computers receive distinct per-computer default liveries"
    );
    assert_eq!(
        cloud.resolved_banner("project-b", true),
        ComputerBanner::Livery {
            family: expected_b.family,
            seed: expected_b.seed,
        }
    );

    // Legacy serialized identities (without `banner` or with `banner_color`) deserialize cleanly.
    let legacy: ComputerIdentity =
        serde_json::from_str(r#"{"shape":"lisa","color":10255447}"#).expect("legacy json");
    assert_eq!(legacy.banner, None);
    assert!(matches!(
        legacy.resolved_banner("project-lisa", true),
        ComputerBanner::Livery { .. }
    ));
    let legacy_color: ComputerIdentity =
        serde_json::from_str(r#"{"shape":"lisa","color":10255447,"banner_color":6393720}"#)
            .expect("legacy banner_color json");
    assert_eq!(
        legacy_color.resolved_banner("project-lisa", true),
        ComputerBanner::Color { color: 0x618F78 }
    );
    let legacy_none: ComputerIdentity = serde_json::from_str(&format!(
        r#"{{"shape":"lisa","color":10255447,"banner_color":{BANNER_COLOR_NONE}}}"#
    ))
    .expect("legacy banner_color=0 json");
    assert_eq!(
        legacy_none.resolved_banner("project-lisa", true),
        ComputerBanner::Neutral
    );

    // Round-trip serialization of explicit `ComputerBanner::Livery`.
    let mut custom = cloud.clone();
    custom.set_banner(ComputerBanner::Livery {
        family: LiveryFamily::Topo,
        seed: 1337,
    });
    let encoded = serde_json::to_string(&custom).expect("serialize");
    let decoded: ComputerIdentity = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(
        decoded.resolved_banner("project-a", true),
        ComputerBanner::Livery {
            family: LiveryFamily::Topo,
            seed: 1337,
        }
    );
}

#[test]
fn legacy_shape_names_deserialize_compatibly() {
    let cases = [
        ("\"laptop\"", ComputerShape::MacBook),
        ("\"imac\"", ComputerShape::IMacG3),
        ("\"classic\"", ComputerShape::Mac1984),
        ("\"crt\"", ComputerShape::AppleII),
        ("\"tower\"", ComputerShape::MacPro13),
        ("\"mini\"", ComputerShape::Spectrum),
        ("\"handheld\"", ComputerShape::Cray1),
        ("\"tablet\"", ComputerShape::Alto),
    ];
    for (json, expected) in cases {
        let parsed: ComputerShape = serde_json::from_str(json).expect(json);
        assert_eq!(parsed, expected, "legacy shape `{json}`");
    }
}

#[test]
fn hardware_model_maps_to_expected_shape() {
    assert_eq!(
        ComputerShape::from_hardware_model("macbookpro18,1"),
        ComputerShape::MacBook
    );
    assert_eq!(
        ComputerShape::from_hardware_model("imac21,1"),
        ComputerShape::IMacG4
    );
    assert_eq!(
        ComputerShape::from_hardware_model("macstudio14,14"),
        ComputerShape::MacPro13
    );
}

#[test]
fn all_shapes_tessellate_hollow_cutouts_without_white_fills() {
    let origin: Point<gpui::Pixels> = point(px(0.), px(0.));
    for dark in [false, true] {
        for &hex in &COMPUTER_COLORS {
            let body = theme::computer_mark_body(hex, dark);
            for &size in &[16.0_f32, 20.0, 24.0, 42.0] {
                let scale = size / 24.;
                for shape in ComputerShape::ALL {
                    let expected_layers = match shape {
                        ComputerShape::Spectrum => 1,
                        ComputerShape::MacBook
                        | ComputerShape::Lisa
                        | ComputerShape::Mac1984
                        | ComputerShape::IMacG3
                        | ComputerShape::MacPro13
                        | ComputerShape::ThinkPad
                        | ComputerShape::Alto => 2,
                        ComputerShape::AppleII
                        | ComputerShape::NextCube
                        | ComputerShape::IMacG4
                        | ComputerShape::Cray1 => 3,
                    };
                    let layers = build_shape_layers(shape, origin, scale, body, dark);
                    assert_eq!(
                        layers.len(),
                        expected_layers,
                        "{shape:?} dark={dark} size={size} tessellation dropped a layer"
                    );
                    for layer in &layers {
                        let c = layer.color();
                        // Every painted layer must carry the body hue (never painted white screens/slots).
                        assert!(
                            (c.r - body.r).abs() < 1e-4
                                && (c.g - body.g).abs() < 1e-4
                                && (c.b - body.b).abs() < 1e-4,
                            "{shape:?} dark={dark} painted non-body color {c:?} (body={body:?})"
                        );
                        if let ShapeLayer::Path { .. } = layer {
                            // Built successfully through Lyon even-odd tessellation.
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn dark_mode_lifts_all_computer_colors_for_crisp_contrast() {
    for &hex in &COMPUTER_COLORS {
        let light = theme::computer_mark_body(hex, false);
        let dark = theme::computer_mark_body(hex, true);
        assert!(
            dark.r > light.r && dark.g > light.g && dark.b > light.b,
            "expected dark lift for #{hex:06X}: light={light:?} dark={dark:?}"
        );
    }
}

#[test]
fn cloud_deterministic_and_cloud_appearance_round_trip() {
    let a1 = ComputerIdentity::cloud_deterministic("01a25197-7860-7818-b275-5e4aead59cf1");
    let a2 = ComputerIdentity::cloud_deterministic("01a25197-7860-7818-b275-5e4aead59cf1");
    assert_eq!(a1, a2);
    assert_ne!(a1.color, COMPUTER_COLORS[0]);

    let mut custom = ComputerIdentity {
        name: Some("My Trash Can".into()),
        shape: ComputerShape::MacPro13,
        color: COMPUTER_COLORS[4],
        banner_color: None,
        banner: Some(ComputerBanner::Livery {
            family: LiveryFamily::Tartan,
            seed: 777,
        }),
    };
    let wire = custom.to_cloud_appearance();
    assert_eq!(wire.shape.as_deref(), Some("macpro13"));
    assert_eq!(wire.color.as_deref(), Some("#9C7C57"));

    // Hydrating on a fresh device (no local cache) restores exact logo, color & banner.
    let fresh = ComputerIdentity::from_cloud_appearance("proj-trash", &wire, None);
    assert_eq!(fresh.shape, ComputerShape::MacPro13);
    assert_eq!(fresh.color, COMPUTER_COLORS[4]);
    assert_eq!(fresh.banner, custom.banner);
    assert_eq!(fresh.name, None);

    // Hydrating when a local alias exists preserves the local alias while taking cloud visuals.
    custom.shape = ComputerShape::AppleII;
    let merged = ComputerIdentity::from_cloud_appearance("proj-trash", &wire, Some(&custom));
    assert_eq!(merged.shape, ComputerShape::MacPro13);
    assert_eq!(merged.name.as_deref(), Some("My Trash Can"));
}
