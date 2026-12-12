use crate::{
    package::{self, Manifest},
    sidebar::*,
};
use gpui_kit::{Styled, px};

fn grid() -> View {
    sidebar()
        .child(computer_grid())
        .child(machine_header())
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(account_footer())
        .export()
        .unwrap()
}

#[test]
fn public_sdk_round_trips_and_merges_only_requested_fields() {
    let official = grid();
    let bytes = serde_json::to_vec(&official).unwrap();
    assert_eq!(package::decode(&bytes, None).unwrap(), official);
    assert_eq!(package::decode(b"{}", Some(&official)).unwrap(), official);
    let mut expected = official.clone();
    expected.machine_header.as_mut().unwrap().height_px = 44;
    assert_eq!(
        package::decode(br#"{"machine_header":{"height_px":44}}"#, Some(&official)).unwrap(),
        expected
    );
    assert!(package::decode(b"{}", None).is_err());
}

#[test]
fn invalid_actions_styles_and_structures_never_reach_render() {
    let official = grid();
    for bad in [
        r#"{"on_click":"run"}"#,
        r#"{"rows":"script"}"#,
        r#"{"source":"machine_tree"}"#,
        r#"{"machine_header":{"height_px":0}}"#,
        r#"{"machine_header":{"height_px":49}}"#,
        r#"{"machine_header":{"trailing_gap_px":13}}"#,
        r#"{"machine_header":{"after_title":[]}}"#,
        r#"{"machine_header":{"after_title":["more"],"trailing":["more"]}}"#,
        r#"{"machine_header":{"after_title":[],"trailing":["execute","new_chat"]}}"#,
        r#"{"machine_header":{"after_title":[],"trailing":[]}}"#,
        r#"{"layout":{"kind":"column","children":[]}}"#,
        r#"{"layout":{"kind":"row","children":[{"kind":"chat_list"}]}}"#,
    ] {
        assert!(
            package::decode(bad.as_bytes(), Some(&official)).is_err(),
            "accepted {bad}"
        );
    }
    let mut view = official.clone();
    view.layout.children.push(view.layout.children[3].clone());
    assert!(view.validate().is_err());
    let mut view = official.clone();
    view.layout.children.remove(3);
    assert!(view.validate().is_err());
    let mut view = official;
    view.layout.children[0].gap_px = 100;
    assert!(view.validate().is_err());
}

#[test]
fn invalid_ids_and_versions_rejected_before_file_access() {
    for id in ["", ".", "../tree", "a/b", "a\\b", "A", "foo.rs", "tree\0"] {
        assert!(!package::valid_id(id));
    }
    let valid = r#"{"schema_version":1,"id":"roomy","target":"agent_sidebar","views":["focus"]}"#;
    assert!(Manifest::parse(valid.as_bytes(), "roomy").is_ok());
    assert!(Manifest::parse(valid.as_bytes(), "other").is_err());
    for bad in [
        valid.replace(":1", ":2"),
        valid.replace("focus", "../tree"),
        valid.replace("focus", "focus\",\"focus"),
        valid.replace("agent_sidebar", "workspace"),
    ] {
        assert!(Manifest::parse(bad.as_bytes(), "roomy").is_err());
    }
}

#[test]
fn bounded_parser_rejects_truncated_and_deep_inputs() {
    let bytes = serde_json::to_vec(&grid()).unwrap();
    for n in 0..bytes.len() {
        assert!(package::decode(&bytes[..n], None).is_err());
    }
    assert!(package::decode(&vec![b' '; package::MAX_BYTES + 1], None).is_err());
    let deep = format!("{}0{}", "[".repeat(500), "]".repeat(500));
    assert!(package::decode(deep.as_bytes(), None).is_err());
}

#[test]
fn unsupported_gpui_properties_and_units_fail_at_export() {
    for grid in [
        computer_grid().hidden(),
        computer_grid().w_full(),
        computer_grid().gap(px(-1.)),
        computer_grid().gap(px(f32::NAN)),
        computer_grid().gap(px(3.5)),
    ] {
        assert!(
            sidebar()
                .child(grid)
                .child(machine_header())
                .child(search_box())
                .child(chat_list(SelectedMachine, SingleLine))
                .child(account_footer())
                .export()
                .is_err()
        );
    }
}

#[test]
fn gpui_spacing_helpers_export_in_design_pixels() {
    let view = sidebar()
        .gap_2()
        .child(computer_grid().gap_1())
        .child(machine_header().h_10())
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine))
        .child(account_footer())
        .export()
        .unwrap();
    assert_eq!(view.layout.gap_px, 8);
    assert_eq!(view.layout.children[0].gap_px, 4);
    assert_eq!(view.machine_header.unwrap().height_px, 40);
}

#[test]
fn each_bundled_json_matches_the_public_official_source() {
    macro_rules! compare {
        ($name:ident) => {{
            mod $name {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/examples/official/agent_sidebar/",
                    stringify!($name),
                    ".rs"
                ));
            }
            let expected = include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui-templates/official/agent_sidebar/",
                stringify!($name),
                ".json"
            ));
            assert_eq!(
                $name::view().export().unwrap(),
                package::decode(expected, None).unwrap()
            );
        }};
    }
    compare!(computer_grid);
    compare!(computer_rail);
    compare!(machine_sections);
    compare!(two_line);
    compare!(tree);
}
