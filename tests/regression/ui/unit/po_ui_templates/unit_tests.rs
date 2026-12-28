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
fn machine_path_groups_are_opt_in_for_existing_sidebar_packages() {
    let classic = serde_json::to_value(grid()).unwrap();
    assert!(classic["machine_header"].get("group_by_path").is_none());
    let view: View = serde_json::from_value(classic).unwrap();
    assert!(!view.machine_header.unwrap().group_by_path);

    let grouped = sidebar()
        .child(computer_grid())
        .child(machine_header().group_by_path())
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(account_footer())
        .export()
        .unwrap();
    let view: View = serde_json::from_value(serde_json::to_value(grouped).unwrap()).unwrap();
    assert!(view.machine_header.unwrap().group_by_path);
}

#[test]
fn machine_type_uses_half_pixels_and_is_independent_of_path_grouping() {
    let export = |title, count| {
        sidebar()
            .child(computer_grid())
            .child(machine_header().title_size(px(title)).count_size(px(count)))
            .child(search_box())
            .child(chat_list(SelectedMachine, SingleLine).flex_1())
            .child(account_footer())
            .export()
    };
    let view = export(12.5, 11.5).unwrap();
    let updated =
        package::decode(br#"{"machine_header":{"group_by_path":true}}"#, Some(&view)).unwrap();
    let original = view.machine_header.unwrap();
    assert!(!original.group_by_path);
    assert_eq!(original.title_size_half_px, Some(25));
    assert_eq!(original.count_size_half_px, Some(23));
    assert_eq!(
        updated.machine_header,
        Some(Header {
            group_by_path: true,
            ..original
        })
    );
    assert!(export(12.25, 11.).is_err());
    assert!(export(18.5, 11.).is_err());
    assert!(export(12., 9.5).is_err());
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
        r#"{"machine_header":{"title_size_half_px":21}}"#,
        r#"{"machine_header":{"count_size_half_px":33}}"#,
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
                    "/../../styles/default/agent_sidebar/",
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

#[path = "../../../../../desktop/ui-templates/examples/midnight/agent_sidebar/express.rs"]
mod express;

#[test]
fn the_poster_is_built_from_native_styled_elements_and_round_trips() {
    let view = express::view().export().unwrap();
    let encoded = serde_json::to_vec(&view).unwrap();
    assert_eq!(package::decode(&encoded, None).unwrap(), view);
    assert!(view.has_wallpaper());
    let row = &view.layout.children[1];
    assert!(row.decorative());
    assert_eq!(row.kind, Kind::Row);
    let title = &row.children[0].children[0];
    assert_eq!(title.value.as_deref(), Some("夜行特急"));
    let actual = title
        .paint
        .apply(gpui_kit::StyleRefinement::default(), true);
    assert_eq!(actual.text.font_size, Some(px(32.).into()));
    assert_eq!(actual.text.font_weight, Some(gpui_kit::FontWeight::BOLD));
    let badge = row.children[1]
        .paint
        .apply(gpui_kit::StyleRefinement::default(), true);
    let expected = gpui_kit::StyleRefinement::default()
        .rounded_full()
        .border_2()
        .size(px(40.));
    assert_eq!(badge.border_widths, expected.border_widths);
    assert_eq!(badge.corner_radii, expected.corner_radii);
    assert_eq!(badge.size, expected.size);
}

#[test]
fn decorative_nodes_are_bounded_and_cannot_swallow_actions() {
    let view = express::view().export().unwrap();
    let data = serde_json::to_value(&view).unwrap();
    for bad in [
        serde_json::json!({"kind":"text","value":"not\nsingle line"}),
        serde_json::json!({"kind":"text","value":"x".repeat(97)}),
        serde_json::json!({"kind":"text","value":"arrow","paint":{"font":255}}),
        serde_json::json!({"kind":"row","paint":{"padding":[0,0,90,0]}}),
        serde_json::json!({"kind":"text","value":"X","paint":{"position":"absolute"}}),
        serde_json::json!({"kind":"row","children":[{"kind":"chat_list"}]}),
        serde_json::json!({"kind":"column","children":[{"kind":"search_box"}]}),
        serde_json::json!({"kind":"column","children":vec![serde_json::json!({"kind":"text","value":"X"});35]}),
        serde_json::json!({"kind":"text","value":"X","paint":{"height":121}}),
    ] {
        let mut modified = data.clone();
        modified["layout"]["children"]
            .as_array_mut()
            .unwrap()
            .push(bad);
        assert!(package::decode(&serde_json::to_vec(&modified).unwrap(), None).is_err());
    }
    for invalid in [
        "../wallpaper.jpg",
        "/tmp/wallpaper.jpg",
        "https://example.org/test.jpg",
    ] {
        let mut v = view.clone();
        v.layout.children[0].value = Some(invalid.into());
        assert!(v.validate().is_err());
    }
    for bad in [
        wallpaper("wallpaper.jpg").w(px(28.)),
        text("X").absolute(),
        stack().flex_row().child(wallpaper("wallpaper.jpg")),
    ] {
        assert!(
            sidebar()
                .child(bad)
                .child(computer_grid())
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
fn a_wallpaper_is_bounded_decorative_data_only() {
    let data = include_bytes!(
        "../../../../../desktop/ui-templates/examples/midnight/agent_sidebar/wallpaper.jpg"
    );
    assert!(package::decode_wallpaper(&data[..data.len() / 2]).is_err());
    assert!(package::decode_wallpaper(&[0xff, 0xd8, 0xff, 0xd9]).is_err());
    assert!(package::decode_wallpaper(&vec![0; package::MAX_WALLPAPER_BYTES + 1]).is_err());
    let mut oversized = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut oversized)
        .encode(&[0; 2049 * 3], 2049, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    assert!(package::decode_wallpaper(&oversized).is_err());
    assert!(package::decode_wallpaper(data).is_ok());
}

#[test]
fn typed_templates_keep_content_and_actions_in_their_own_regions() {
    use crate::surface::*;
    assert!(pane().child(pane_content()).export(Region::Pane).is_err());
    assert!(
        pane()
            .child(pane_header())
            .child(pane_content())
            .child(pane_content())
            .export(Region::Pane)
            .is_err()
    );
    assert!(panel().child(message_body()).export(Region::Panel).is_err());
    assert!(
        panel()
            .child(wallpaper("../../private.jpg"))
            .export(Region::Panel)
            .is_err()
    );
    assert!(
        panel()
            .child(text("hide").absolute())
            .export(Region::Panel)
            .is_err()
    );
    assert!(
        assistant_message()
            .child(message_actions())
            .export(Region::AssistantMessage)
            .is_err()
    );
    assert!(
        panel()
            .child(new_chat_button())
            .child(new_chat_button())
            .export(Region::Panel)
            .is_err()
    );
    let mut too_big = panel();
    for _ in 0..96 {
        too_big = too_big.child(text("limit"))
    }
    assert!(too_big.export(Region::Panel).is_err());
    let frame = panel()
        .child(local_time())
        .child(toggle_details())
        .child(details().child(running_count()))
        .export(Region::Panel)
        .unwrap();
    assert!(frame.validate(Region::Layout).is_err());
}
#[test]
fn the_embedded_workbench_is_a_public_v2_package() {
    let bundle = crate::bundle::Bundle::parse(
        include_bytes!("../../../../../assets/ui-templates/official/workbench.json"),
        "official",
    )
    .unwrap();
    assert_eq!(bundle.templates.len(), 32);
    assert_eq!(bundle.sidebar.len(), 5);
    let mut invalid = serde_json::to_value(&bundle).unwrap();
    invalid["templates"]["pane"]["root"]["children"][1]["on_click"] = serde_json::json!("exec");
    assert!(
        crate::bundle::Bundle::parse(&serde_json::to_vec(&invalid).unwrap(), "official").is_err()
    );
}

#[test]
fn launcher_and_native_card_overrides_are_scoped_and_inherit_when_omitted() {
    use crate::surface::*;
    let tray = |button| {
        launcher()
            .place_button(button)
            .child(launcher_body())
            .export(Region::Launcher)
    };
    let button = PlaceButton {
        height_px: 34,
        fill: PlaceFill::Selected,
        ..Default::default()
    };
    let base = tray(button).unwrap();
    let mut old = launcher()
        .child(launcher_body())
        .export(Region::Launcher)
        .unwrap();
    assert!(old.metrics.place_button.is_none());
    old.inherit(&base, Region::Launcher).unwrap();
    assert_eq!(old.metrics.place_button, Some(button));
    let mut explicit = tray(PlaceButton::default()).unwrap();
    explicit.inherit(&base, Region::Launcher).unwrap();
    assert_eq!(
        explicit.metrics.place_button.unwrap().fill,
        PlaceFill::Transparent
    );
    for invalid in [
        PlaceButton {
            height_px: 37,
            ..button
        },
        PlaceButton {
            height_px: 24,
            icon_px: 24,
            ..button
        },
        PlaceButton {
            radius_px: 18,
            ..button
        },
        PlaceButton {
            gap_px: 13,
            ..button
        },
    ] {
        assert!(tray(invalid).is_err());
    }
    assert!(
        chat_card()
            .place_button(button)
            .child(card_body())
            .export(Region::ChatCard)
            .is_err()
    );
    let card = |title| {
        chat_card()
            .title_color(title)
            .child(card_body())
            .export(Region::ChatCard)
    };
    let ink = TitleColor::Rgba(0x718293ff);
    let primary = card(ink).unwrap();
    let mut old = chat_card()
        .child(card_body())
        .export(Region::ChatCard)
        .unwrap();
    old.inherit(&primary, Region::ChatCard).unwrap();
    assert_eq!(old.root.states.title, Some(ink));
    let mut explicit = card(TitleColor::Text).unwrap();
    explicit.inherit(&primary, Region::ChatCard).unwrap();
    assert_eq!(explicit.root.states.title, Some(TitleColor::Text));
    assert!(card(TitleColor::Rgba(0x71829300)).is_err());
    assert!(
        launcher()
            .title_color(ink)
            .child(launcher_body())
            .export(Region::Launcher)
            .is_err()
    );
}

#[test]
fn official_workbench_templates_match_the_checked_in_gpui_builders() {
    use crate::{bundle::Bundle, surface::Region};
    let embedded = Bundle::parse(
        include_bytes!("../../../../../assets/ui-templates/official/workbench.json"),
        "official",
    )
    .unwrap();
    macro_rules! compare {
        ($area:literal,$source:ident,$region:ident) => {
            mod $source {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../styles/default/",
                    $area,
                    "/",
                    stringify!($source),
                    ".rs"
                ));
            }
            assert_eq!(
                embedded.templates[&Region::$region],
                $source::view().export(Region::$region).unwrap()
            );
        };
    }
    compare!("agent_bench", workbench, Workbench);
    compare!("agent_bench", pane, Pane);
    compare!("agent_bench", pane_header, PaneHeader);
    compare!("agent_bench", launcher, Launcher);
    compare!("chat", layout, Layout);
    compare!("chat", composer, Composer);
    compare!("chat", user_message, UserMessage);
    compare!("chat", assistant_message, AssistantMessage);
    compare!("agent_bench", new_machine, NewMachine);
    compare!("chat", session_menu, SessionMenu);
    compare!("chat", history, SessionHistory);
    mod activity {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/chat/activity.rs"
        ));
    }
    let expected = puppyone_ui::ActivityLayouts::compile(false, activity::view).unwrap();
    assert_eq!(embedded.activity.as_ref(), Some(&expected));
    compare!("chat", markdown, Markdown);
    compare!("agent_sidebar/components", chat_card, ChatCard);
    compare!("agent_sidebar/components", computer_tile, ComputerTile);
    {
        compare!("context_drawer/files", layout, Files);
        compare!("context_drawer/files", card, FileCard);
    }
    {
        compare!("context_drawer/files", tree, FileTree);
    }
    {
        compare!("context_drawer/files", state, FileState);
    }
    {
        compare!("context_drawer/files", preview, Preview);
        compare!("context_drawer/files", markdown, FileMarkdown);
    }
    {
        compare!("context_drawer/screen", layout, Screen);
    }
    {
        compare!("context_drawer/screen", activation, ScreenActivation);
    }
    {
        compare!("context_drawer/browser", layout, Browser);
    }
    {
        compare!("context_drawer/history", git, Git);
    }
    {
        compare!("context_drawer/history", layout, History);
    }
    {
        compare!("context_drawer/history", record, Record);
    }
    {
        compare!("context_drawer/settings", layout, ComputerSettings);
    }
    {
        compare!("context_drawer/host_tools", layout, ComputerTools);
    }
    compare!("terminal", theme, TerminalTheme);
    {
        compare!("terminal", layout, Terminal);
    }
    {
        compare!("context_drawer", layout, Drawer);
    }
}

#[test]
fn split_actions_accept_old_or_new_but_never_mount_twice() {
    use crate::surface::*;
    let form = |leading: Widget| {
        composer()
            .child(attachments())
            .child(text_editor())
            .child(leading)
            .child(
                stack()
                    .flex_row()
                    .child(spacer())
                    .child(model_picker())
                    .child(primary_action()),
            )
    };
    let split = || {
        stack()
            .flex_row()
            .child(sync_toggle())
            .child(attach_button())
            .child(visibility_toggle())
    };
    let current = form(split()).export(Region::Composer).unwrap();
    let old = form(stack().flex_row().child(leading_actions()))
        .export(Region::Composer)
        .unwrap();
    for layout in [current, old] {
        let bytes = serde_json::to_vec(&layout).unwrap();
        let decoded: Layout = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(layout, decoded);
        decoded.validate(Region::Composer).unwrap();
    }
    assert!(
        form(split().child(leading_actions()))
            .export(Region::Composer)
            .is_err()
    );
    assert!(
        form(split().child(sync_toggle()))
            .export(Region::Composer)
            .is_err()
    );
    assert!(
        form(split())
            .child(text_editor())
            .export(Region::Composer)
            .is_err()
    );
    assert!(
        form(stack().flex_row().child(attach_button()))
            .export(Region::Composer)
            .is_err()
    );
}

#[test]
fn component_data_rejects_invalid_placement_and_duplicate_native_targets() {
    use crate::surface::*;
    let bad = [
        (Region::ChatCard, chat_card().child(chat_subtitle())),
        (
            Region::ChatCard,
            chat_card().child(card_body()).child(chat_title()),
        ),
        (Region::Terminal, terminal_page().child(shell_icon())),
        (
            Region::Terminal,
            terminal_page()
                .child(terminal_grid())
                .child(terminal_grid()),
        ),
        (
            Region::Terminal,
            terminal_page().child(terminal_grid().w(px(1.))),
        ),
        (
            Region::TerminalTheme,
            terminal_theme().terminal_font("bad\nfont"),
        ),
        (
            Region::TerminalTheme,
            terminal_theme().child(terminal_grid()),
        ),
        (
            Region::Drawer,
            context_drawer()
                .child(active_surface())
                .child(files_button()),
        ),
        (
            Region::Drawer,
            context_drawer()
                .child(drawer_header())
                .child(active_surface())
                .child(more_button()),
        ),
        (
            Region::Files,
            files_page().child(file_viewport()).child(search_button()),
        ),
        (
            Region::FileCard,
            file_card().child(file_name()).child(search_button()),
        ),
        (
            Region::UserMessage,
            user_message()
                .child(message_body())
                .child(message_actions())
                .child(copy_button()),
        ),
        (
            Region::UserMessage,
            user_message()
                .child(message_body())
                .child(copy_button())
                .child(streaming_indicator()),
        ),
        (
            Region::Activity,
            activity().child(activity_body()).child(activity_title()),
        ),
        (
            Region::Markdown,
            markdown().child(code_block().child(stack().flex_row().child(code_language()))),
        ),
        (
            Region::Markdown,
            markdown().child(
                code_block().child(
                    stack()
                        .flex_row()
                        .child(copy_button())
                        .child(new_terminal_button()),
                ),
            ),
        ),
    ];
    for (region, tree) in bad {
        assert!(tree.export(region).is_err(), "{region:?}")
    }
}

#[test]
fn malformed_region_invalidates_the_entire_serialized_package() {
    use crate::bundle::Bundle;
    use crate::surface::*;
    let mut bundle = Bundle {
        schema_version: 2,
        id: "check".into(),
        ..Default::default()
    };
    for (r, w) in [
        (Region::Terminal, terminal_page().child(terminal_grid())),
        (Region::ChatCard, chat_card().child(chat_title())),
        (
            Region::Files,
            files_page().child(files_toolbar()).child(file_viewport()),
        ),
        (
            Region::AssistantMessage,
            assistant_message()
                .child(message_body())
                .child(copy_button()),
        ),
        (
            Region::Markdown,
            markdown().child(
                code_block().child(
                    stack()
                        .flex_row()
                        .child(code_language())
                        .child(copy_button()),
                ),
            ),
        ),
    ] {
        bundle.templates.insert(r, w.export(r).unwrap());
    }
    let bytes = serde_json::to_vec(&bundle).unwrap();
    assert_eq!(Bundle::parse(&bytes, "check").unwrap(), bundle);
    for r in bundle.templates.keys() {
        let mut broken: Bundle = serde_json::from_slice(&bytes).unwrap();
        let root = &mut broken.templates.get_mut(r).unwrap().root;
        root.children.push(root.children[0].clone());
        assert!(Bundle::parse(&serde_json::to_vec(&broken).unwrap(), "check").is_err());
    }
}

#[test]
fn one_transcript_can_share_a_row_with_tasks_while_the_dock_moves() {
    use crate::surface::*;
    let layout = || chat_page().child(dock()).child(status_region());
    let row = || stack().flex_row().child(transcript_region().flex_1());
    assert!(
        layout()
            .child(row().child(task_bar()))
            .export(Region::Layout)
            .is_ok()
    );
    assert!(
        layout()
            .child(task_bar())
            .child(row().child(dock()))
            .export(Region::Layout)
            .is_err()
    );
    assert!(
        layout()
            .child(task_bar())
            .child(row().child(transcript_region()))
            .export(Region::Layout)
            .is_err()
    );
}

#[test]
fn flat_and_grouped_drawer_sources_resolve_to_the_same_region() {
    use crate::surface::Region;
    for (old, new, expected) in [
        ("files", "layout", Region::Files),
        ("file_card", "card", Region::FileCard),
    ] {
        assert_eq!(
            Region::from_source("context_drawer", old).unwrap(),
            expected
        );
        assert_eq!(
            Region::from_source("context_drawer/files", new).unwrap(),
            expected
        );
    }
    assert!(Region::from_source("context_drawer/files/..", "layout").is_err());
}

#[test]
fn drawer_layouts_validate_real_control_ownership_and_multiplicity() {
    use crate::surface::*;
    use gpui_kit::{Styled, px, rgb};
    let live = || {
        screen_page()
            .child(control_button())
            .child(display_options())
            .child(screen_viewport().flex_1())
    };
    assert!(
        live()
            .child(screenshot_button())
            .child(reconnect_button())
            .export(Region::Screen)
            .is_ok()
    );
    for (region, invalid) in [
        (Region::Screen, live().child(screen_viewport())),
        (Region::Screen, live().child(editor_viewport())),
        (
            Region::Drawer,
            context_drawer()
                .child(files_button())
                .child(more_button())
                .child(collapse_button())
                .child(active_surface())
                .child(screen_viewport()),
        ),
        (
            Region::Screen,
            screen_page()
                .child(control_button())
                .child(display_options())
                .child(stack().h(px(40.)).child(stack().child(screen_viewport()))),
        ),
        (
            Region::Screen,
            screen_page()
                .child(screen_viewport())
                .child(display_options()),
        ),
        (Region::Screen, live().child(native_body())),
        (
            Region::Screen,
            live().child(power_button()).child(power_button()),
        ),
        (
            Region::ScreenActivation,
            screen_activation()
                .child(notice_title())
                .child(notice_action()),
        ),
        (
            Region::Browser,
            browser_page()
                .child(browser_viewport())
                .child(back_button()),
        ),
        (
            Region::FileTree,
            file_tree_row()
                .child(expand_button())
                .child(file_name())
                .child(tree_indent().w(px(99.))),
        ),
        (
            Region::Preview,
            preview_page()
                .child(back_button())
                .child(editor_viewport())
                .child(editor_viewport()),
        ),
        (Region::FileState, files_state().child(notice_body())),
        (
            Region::Record,
            history_record().child(record_title()).child(power_button()),
        ),
        (
            Region::Git,
            git_page()
                .child(changes_viewport())
                .child(history_toolbar()),
        ),
        (
            Region::History,
            history_page()
                .child(history_viewport())
                .child(history_toolbar()),
        ),
        (
            Region::ComputerSettings,
            settings_page().child(delete_computer()),
        ),
        (
            Region::ComputerTools,
            host_tools_page().child(tool_tabs()).child(tool_viewport()),
        ),
        (
            Region::ComputerTools,
            host_tools_page()
                .child(native_body())
                .hover_bg(rgb(0xffffff)),
        ),
    ] {
        assert!(
            invalid.export(region).is_err(),
            "accepted invalid {region:?}"
        );
    }
}

#[test]
fn untrusted_data_cannot_rebind_a_screen_action_to_another_page() {
    use crate::{bundle::Bundle, surface::*};
    let mut bundle = Bundle {
        schema_version: 2,
        id: "monitor".into(),
        ..Default::default()
    };
    let layout = screen_page()
        .child(screen_viewport())
        .child(control_button())
        .child(display_options())
        .child(power_button())
        .export(Region::Screen)
        .unwrap();
    bundle.templates.insert(Region::Screen, layout);
    let encode = |b: &Bundle| serde_json::to_vec(b).unwrap();
    Bundle::parse(&encode(&bundle), "monitor").unwrap();
    for slot in [
        Slot::DeleteComputer,
        Slot::NewTerminal,
        Slot::NewChat,
        Slot::ScreenViewport,
        Slot::EditorViewport,
    ] {
        bundle
            .templates
            .get_mut(&Region::Screen)
            .unwrap()
            .root
            .children[3]
            .slot = slot;
        assert!(Bundle::parse(&encode(&bundle), "monitor").is_err());
    }
}

#[test]
fn drawer_markdown_only_styles_existing_document_elements() {
    use crate::surface::*;
    use gpui_kit::{Styled, px, rgb};
    let region = Region::from_source("context_drawer/files", "markdown").unwrap();
    assert_eq!(region, Region::FileMarkdown);
    assert_ne!(region, Region::Markdown);
    let page = markdown()
        .column_width(px(540.))
        .gutter(px(28.))
        .child(table().bg(rgb(0x331133)).text_color(rgb(0xffffff)))
        .export(region)
        .unwrap();
    assert_eq!(page.metrics.width, Some(540));
    assert_eq!(page.metrics.gutter, Some(28));
    assert!(
        markdown()
            .child(heading().text_color(rgb(0xabcdef)))
            .export(region)
            .is_ok()
    );
    for bad in [
        markdown().gutter(px(20.)).child(quote()),
        markdown().gutter(px(65.)).child(quote()),
        markdown().column_width(px(300.)).child(heading()),
        markdown().child(quote().text_color(gpui_kit::rgba(0xabcdef00))),
        markdown().child(heading().bg(rgb(0x121212))),
        markdown().child(paragraph().border_1()),
        markdown().child(text("replace the document")),
        markdown().child(copy_button()),
        markdown().child(code_block().child(copy_button())),
        markdown().child(table().p_1()),
        markdown().child(quote()).child(quote()),
        markdown().child(paragraph().text_size(px(11.))),
        markdown().child(paragraph().text_size(px(20.)).line_height(px(21.))),
        markdown().child(heading().h(px(30.))),
        markdown().child(wallpaper("wallpaper.jpg")),
    ] {
        assert!(bad.export(region).is_err());
    }
    let mut data = markdown().child(quote()).export(region).unwrap();
    data.root.children[0].slot = Slot::EditorViewport;
    assert!(data.validate(region).is_err());
}

#[test]
fn template_studio_validates_both_modes_as_a_single_contract() {
    use crate::{
        bundle::{Adaptive, Bundle},
        for_appearance, is_dark,
    };
    let make = || {
        let mut b = Bundle {
            schema_version: 2,
            id: "ink".into(),
            ..Default::default()
        };
        let mut v = grid();
        v.machine_header.as_mut().unwrap().height_px = if is_dark() { 38 } else { 32 };
        b.sidebar.insert("grid".into(), v);
        b
    };
    let mut pair = Adaptive {
        schema_version: 3,
        id: "ink".into(),
        light: for_appearance(false, make),
        dark: for_appearance(true, make),
    };
    assert!(!is_dark());
    assert_ne!(pair.light, pair.dark);
    let check = |p: &Adaptive| Adaptive::parse(&serde_json::to_vec(p).unwrap(), "ink");
    assert!(check(&pair).is_ok());
    pair.dark.id = "other".into();
    assert!(check(&pair).is_err());
    pair.dark.id = "ink".into();
    pair.dark.sidebar.insert("other".into(), grid());
    assert!(check(&pair).is_err());
    pair.dark.sidebar.remove("other");
    pair.dark
        .sidebar
        .get_mut("grid")
        .unwrap()
        .machine_header
        .as_mut()
        .unwrap()
        .height_px = 1;
    assert!(check(&pair).is_err());
    assert!(crate::bundle::asset_name("../bad").is_err());
}

#[test]
fn template_studio_examples_follow_the_export_mode() {
    use crate::surface::Region;
    mod files {
        include!("../../../../../desktop/ui-templates/examples/ink/context_drawer/files/layout.rs");
    }
    mod reading {
        include!(
            "../../../../../desktop/ui-templates/examples/ink/context_drawer/files/markdown.rs"
        );
    }
    for (key, view) in [
        (Region::Files, files::view as fn() -> crate::surface::Widget),
        (Region::FileMarkdown, reading::view),
    ] {
        let light = crate::for_appearance(false, view).export(key).unwrap();
        let dark = crate::for_appearance(true, view).export(key).unwrap();
        assert_ne!(light.root.paint.background, dark.root.paint.background);
    }
}

/// A computer tile is a square card holding only its computer's mark: the
/// status light, clicks and the selected tint stay with the host. It may
/// name fixed card, hover and selected colours, and it fits the 48px rail.
#[test]
fn a_computer_tile_is_a_square_card_around_its_mark() {
    use crate::surface::*;
    use gpui_kit::{Styled, px, rgba};
    let tile = || computer_tile().w(px(40.)).h(px(40.)).rounded(px(10.));
    assert!(
        tile()
            .child(computer_icon().w(px(22.)).h(px(22.)))
            .export(Region::ComputerTile)
            .is_ok()
    );
    assert!(
        tile()
            .bg(rgba(0x2d2b260a))
            .hover_bg(rgba(0x2d2b2613))
            .selected_bg(rgba(0x6d7d4d40))
            .child(computer_icon())
            .export(Region::ComputerTile)
            .is_ok(),
        "a skin may name the card's own colours"
    );
    assert!(
        tile().export(Region::ComputerTile).is_err(),
        "the mark is required"
    );
    assert!(
        tile()
            .child(computer_icon())
            .child(status_led())
            .export(Region::ComputerTile)
            .is_err(),
        "the status light is the host's"
    );
    assert!(
        computer_tile()
            .w(px(40.))
            .h(px(32.))
            .child(computer_icon())
            .export(Region::ComputerTile)
            .is_err(),
        "a tile is square"
    );
    assert!(
        computer_tile()
            .w(px(48.))
            .h(px(48.))
            .child(computer_icon())
            .export(Region::ComputerTile)
            .is_err(),
        "a tile fits the 48px rail"
    );
    assert!(
        tile()
            .child(computer_icon().w(px(40.)).h(px(40.)))
            .export(Region::ComputerTile)
            .is_err(),
        "the mark stays inside its card"
    );
}

#[test]
fn rust_theme_exports_both_appearances_without_a_layout_or_a_sidecar() {
    use crate::{
        bundle::{Adaptive, Bundle},
        theme::{Length, Snapshot, Theme, rgb},
    };
    let make = |dark| {
        crate::for_appearance(dark, || {
            let snapshot = Snapshot::capture(|t: &mut Theme| {
                t.style.agent_sidebar =
                    Some(rgb(if crate::is_dark() { 0x132433 } else { 0xabcdee }));
                t.markdown.block_gap = Some(Length::Px(17.));
                t.table.radius = Some(Length::Px(6.));
            })
            .unwrap();
            Bundle {
                schema_version: 2,
                id: "test".into(),
                theme: Some(snapshot),
                ..Default::default()
            }
        })
    };
    let pair = Adaptive {
        schema_version: 3,
        id: "test".into(),
        light: make(false),
        dark: make(true),
    };
    let bytes = serde_json::to_vec(&pair).unwrap();
    let pair = Adaptive::parse(&bytes, "test").unwrap();
    let themes = [
        pair.light.theme.unwrap().entry(false).unwrap(),
        pair.dark.theme.unwrap().entry(true).unwrap(),
    ];
    let registry = po_theme::Registry::with_installed(vec![po_theme::Family {
        id: "test".into(),
        name: "test".into(),
        author: None,
        themes: themes.into(),
    }]);
    for (dark, expected) in [(false, 0xabcdeeff), (true, 0x132433ff)] {
        let (resolved, problems) = registry.resolve("test", po_theme::Appearance::from_dark(dark));
        assert!(problems.is_empty());
        assert_eq!(resolved.style.agent_sidebar.packed(), expected);
        assert_eq!(resolved.markdown.block_gap, Length::Px(17.));
        assert_eq!(resolved.table.radius, Length::Px(6.));
    }
    let bad = |v: &mut serde_json::Value| {
        assert!(Adaptive::parse(&serde_json::to_vec(v).unwrap(), "test").is_err())
    };
    let mut data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    data["dark"]["theme"]["style"]["unknown"] = serde_json::json!(123);
    bad(&mut data);
    data = serde_json::from_slice(&bytes).unwrap();
    data["light"]["theme"]["markdown"]["block.gap"] = serde_json::json!({"Text":"invalid"});
    bad(&mut data);
    data = serde_json::from_slice(&bytes).unwrap();
    data["dark"]["theme"] = serde_json::Value::Null;
    bad(&mut data);
    assert!(Snapshot::capture(|t| t.markdown.block_gap = Some(Length::Px(f32::NAN))).is_err());
    assert!(Snapshot::capture(|t| t.markdown.content_line_height = Some(0.)).is_err());
    assert!(Snapshot::capture(|t| t.markdown.content_size_small = Some(Length::Px(0.))).is_err());
    assert!(
        Snapshot::capture(|t| t.markdown.code_block_line_height = Some(Length::Em(100.))).is_err()
    );
    let mut bad_line: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    bad_line["dark"]["theme"]["markdown"]["content.line.height"] = serde_json::json!({"Number":0});
    bad(&mut bad_line);
}

#[test]
fn author_and_installed_data_enforce_the_same_ink_limits() {
    use crate::{bundle::Bundle, surface::*};
    let build = |body| {
        user_message()
            .child(body)
            .child(message_actions())
            .export(Region::UserMessage)
    };
    assert!(build(message_body().font_family("x".repeat(65))).is_err());
    assert!(build(message_body().shadow(drop_shadow(0., 2., 49., gpui_kit::rgb(0)))).is_err());
    let template = build(
        message_body()
            .italic()
            .font_family("Georgia")
            .border_l(px(2.))
            .rounded(px(0.))
            .shadow(drop_shadow(2., 3., 8., gpui_kit::rgb(0))),
    )
    .unwrap();
    let bundle = Bundle {
        schema_version: 2,
        id: "ink".into(),
        templates: [(Region::UserMessage, template)].into(),
        ..Default::default()
    };
    let bytes = serde_json::to_vec(&bundle).unwrap();
    assert_eq!(Bundle::parse(&bytes, "ink").unwrap(), bundle);
    for field in ["family", "blur", "x", "spread"] {
        let mut b: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let p = &mut b["templates"]["user_message"]["root"]["children"][0]["paint"];
        if field == "family" {
            p["family"] = serde_json::json!("x".repeat(65));
        } else {
            p["shadow"][field] = serde_json::json!(49);
        }
        assert!(
            Bundle::parse(&serde_json::to_vec(&b).unwrap(), "ink").is_err(),
            "{field}"
        );
    }
}

#[test]
fn launcher_portrait_is_explicit_and_cannot_displace_the_composer() {
    use crate::surface::*;
    let make = |path: &str| {
        launcher()
            .child(portrait(path))
            .child(speech_bubble("Ready?").text_size(px(23.)))
            .child(launcher_body())
            .export(Region::Launcher)
    };
    let layout = make("assets/images/sample.png").unwrap();
    assert!(layout.root.find(Slot::Portrait).is_some());
    assert!(make("../sample.png").is_err());
    assert!(make("assets/images/../../file.png").is_err());
    assert!(make("assets/images/sample.jpg").is_err());
    assert!(
        launcher()
            .child(speech_bubble(""))
            .child(launcher_body())
            .export(Region::Launcher)
            .is_err()
    );
    assert!(
        launcher()
            .child(portrait("assets/images/sample.png"))
            .child(launcher_body())
            .export(Region::Launcher)
            .is_err()
    );
    assert!(
        launcher()
            .child(speech_bubble("Go"))
            .export(Region::Launcher)
            .is_err()
    );
    assert!(
        launcher()
            .child(speech_bubble("Go"))
            .child(launcher_body())
            .export(Region::Launcher)
            .is_ok()
    );
    assert!(
        chat_page()
            .child(portrait("assets/images/sample.png"))
            .export(Region::Layout)
            .is_err()
    );
    assert!(crate::package::decode_portrait(b"invalid").is_err());
}

#[test]
fn sparse_message_frames_replay_edges_and_explicit_zero_after_export() {
    use crate::surface::*;
    use gpui_kit::StyleRefinement;
    let paint = |body| {
        let layout = user_message()
            .child(body)
            .child(message_actions())
            .export(Region::UserMessage)
            .unwrap();
        let bytes = serde_json::to_vec(&layout).unwrap();
        let installed: Layout = serde_json::from_slice(&bytes).unwrap();
        installed.root.find(Slot::Body).unwrap().paint.frame()
    };
    let native = || {
        StyleRefinement::default()
            .px(px(13.))
            .py(px(7.))
            .border_1()
            .rounded(px(12.))
    };
    let apply = |b| paint(b).apply(native(), false);
    assert_eq!(apply(message_body()), native());
    assert_eq!(apply(message_body().p(px(0.))), native().p(px(0.)));
    assert_eq!(apply(message_body().px(px(19.))), native().px(px(19.)));
    assert_eq!(apply(message_body().pt(px(0.))), native().pt(px(0.)));
    assert_eq!(
        apply(message_body().border(px(0.))),
        native().border(px(0.))
    );
    assert_eq!(
        apply(message_body().border_l(px(0.))),
        native().border_l(px(0.))
    );
    assert_eq!(
        apply(message_body().rounded(px(0.))),
        native().rounded(px(0.))
    );
}

#[test]
fn inherited_frames_are_validated_and_measured_after_slot_matching() {
    use crate::{bundle::Bundle, surface::*};
    let reference = Bundle::parse(
        include_bytes!("../../../../../assets/ui-templates/official/workbench.json"),
        "official",
    )
    .unwrap();
    let inherit = |widget: Widget, region| -> Result<Layout, String> {
        let exported = widget.export(region)?;
        let mut layout: Layout =
            serde_json::from_slice(&serde_json::to_vec(&exported).unwrap()).unwrap();
        layout.inherit(&reference.templates[&region], region)?;
        Ok(layout)
    };
    let message = |body| user_message().child(message_actions()).child(body);
    let row = inherit(message(message_body().px(px(19.))), Region::UserMessage).unwrap();
    let paint = &row.root.find(Slot::Body).unwrap().paint;
    assert_eq!(
        (
            paint.horizontal_inset(),
            paint.vertical_inset(),
            paint.radius_px()
        ),
        (38, 14, Some(12))
    );
    assert_eq!(row.root.children[0].slot, Slot::Actions);
    let card = inherit(
        message(message_body().p(px(0.)).rounded(px(0.))),
        Region::UserMessage,
    )
    .unwrap();
    let paint = &card.root.find(Slot::Body).unwrap().paint;
    assert_eq!(
        (
            paint.horizontal_inset(),
            paint.vertical_inset(),
            paint.radius_px()
        ),
        (0, 0, Some(0))
    );

    let compose = |editor| {
        composer()
            .border_l(px(0.))
            .child(attachments())
            .child(editor)
            .child(
                stack()
                    .flex_row()
                    .gap(px(0.))
                    .child(leading_actions())
                    .child(spacer())
                    .child(model_picker())
                    .child(primary_action()),
            )
    };
    let page = inherit(compose(text_editor().pb(px(0.))), Region::Composer).unwrap();
    assert_eq!(page.root.paint.horizontal_inset(), 1);
    assert_eq!(page.root.paint.vertical_inset(), 2);
    assert_eq!(page.root.find(Slot::Row).unwrap().gap_px(), 0);
    assert_eq!(
        page.root.find(Slot::Editor).unwrap().paint.vertical_inset(),
        12
    );
    // A valid 20px top by itself exceeds the input budget after adding 6px below.
    assert!(inherit(compose(text_editor().pt(px(20.))), Region::Composer).is_err());
    let console = inherit(
        terminal_page().child(terminal_grid().p(px(0.))),
        Region::Terminal,
    )
    .unwrap();
    let grid = &console.root.find(Slot::TerminalGrid).unwrap().paint;
    assert_eq!((grid.horizontal_inset(), grid.vertical_inset()), (0, 0));
}

#[test]
fn legacy_numeric_frames_decode_and_untrusted_overrides_stay_bounded() {
    use crate::paint::Paint;
    use gpui_kit::StyleRefinement;
    let legacy: Paint = serde_json::from_str(r#"{"padding":[2,3,4,5],"border":1}"#).unwrap();
    assert_eq!(
        (legacy.horizontal_inset(), legacy.vertical_inset()),
        (10, 8)
    );
    let mut custom: Paint =
        serde_json::from_str(r#"{"padding":[null,0,null,null],"edges":[0,null,null,null]}"#)
            .unwrap();
    custom.inherit_frame(&legacy);
    assert_eq!((custom.horizontal_inset(), custom.vertical_inset()), (7, 7));
    let native = StyleRefinement::default();
    assert_eq!(
        custom.apply(native.clone(), false),
        native
            .pt(px(2.))
            .pr(px(0.))
            .pb(px(4.))
            .pl(px(5.))
            .border_1()
            .border_t(px(0.))
    );
    for data in [
        r#"{"border":0,"edges":[1,null,null,null]}"#,
        r#"{"padding":[null,25,null,null]}"#,
        r#"{"edges":[5,0,0,0]}"#,
    ] {
        assert!(
            serde_json::from_str::<Paint>(data)
                .unwrap()
                .height(false, 0)
                .is_err()
        );
    }
}

#[path = "../../../../../styles/default/theme.rs"]
mod reference_theme;

#[test]
fn the_published_default_matches_recovery_in_both_modes_and_keeps_one_mode_edits() {
    use crate::theme::{Snapshot, rgba};
    for dark in [false, true] {
        crate::for_appearance(dark, || {
            let reference = Snapshot::capture(reference_theme::theme).unwrap();
            assert!(reference.is_neutral(dark));
            let edited = Snapshot::capture(|theme| {
                reference_theme::theme(theme);
                if crate::is_dark() {
                    theme.style.composer_focus = Some(rgba(0));
                }
            })
            .unwrap();
            assert_eq!(edited.is_neutral(dark), !dark);
        });
    }
}

#[test]
fn agent_dialogs_preserve_native_controls_and_reject_unusable_geometry() {
    use crate::surface::*;
    use gpui_kit::{Styled, px};
    let page = || new_machine().child(machine_header()).child(machine_hero());
    assert!(page().export(Region::NewMachine).is_err());
    assert!(
        page()
            .child(machine_body())
            .child(machine_body())
            .export(Region::NewMachine)
            .is_err()
    );
    assert!(
        page()
            .column_width(px(1100.))
            .child(machine_body())
            .export(Region::NewMachine)
            .is_err()
    );
    let menu = || {
        session_menu()
            .child(provider_rail().w(px(48.)).p(px(8.)))
            .child(provider_button().size(px(32.)))
    };
    assert!(
        menu()
            .column_width(px(320.))
            .menu_height(px(390.))
            .export(Region::SessionMenu)
            .is_ok()
    );
    assert!(
        menu()
            .menu_height(px(1.))
            .export(Region::SessionMenu)
            .is_err()
    );
    assert!(menu().menu_height(px(420.)).export(Region::Layout).is_err());
    let history = || {
        session_history()
            .child(history_toolbar())
            .child(history_viewport())
            .child(history_footer())
    };
    assert!(
        history()
            .child(conversation_row().h(px(3.)))
            .export(Region::SessionHistory)
            .is_err()
    );
    assert!(
        history()
            .child(conversation_row().h(px(36.)))
            .export(Region::SessionHistory)
            .is_ok()
    );
}

mod editable_variants {
    use crate::theme::*;
    mod warm {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/variants/warm.rs"
        ));
    }
    mod github {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/variants/github.rs"
        ));
    }
    mod graphite {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/variants/graphite.rs"
        ));
    }
    mod newspaper {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/variants/newspaper.rs"
        ));
    }

    #[test]
    fn author_variants_and_builtin_menu_resolve_to_the_same_values() {
        let registry = po_theme::Registry::builtin();
        for dark in [false, true] {
            crate::for_appearance(dark, || {
                let appearance = po_theme::Appearance::from_dark(dark);
                let check = |id: &str, render: fn(&mut Theme)| {
                    let actual = Snapshot::capture(render).unwrap().entry(dark).unwrap();
                    let expected = registry.family(id).unwrap().theme(appearance).unwrap();
                    assert_eq!(
                        po_theme::resolve::resolve_all(&[&actual], appearance).0,
                        po_theme::resolve::resolve_all(&[expected], appearance).0,
                        "{id}"
                    );
                };
                check("default.warm", |t| warm::apply(t, is_dark(), rgba));
                check("default.graphite", |t| graphite::apply(t, is_dark(), rgba));
                check("default.github", |t| github::apply(t, is_dark(), rgba));
                check("default.newspaper", |t| {
                    newspaper::apply(t, is_dark(), rgba)
                });
            });
        }
    }
}

#[test]
fn a_dock_can_override_default_spacing_but_cannot_constrain_the_editor() {
    use crate::surface::*;
    let page = |dock| {
        chat_page()
            .child(task_bar())
            .child(status_region())
            .child(transcript_region().flex_1())
            .child(dock)
    };
    assert!(page(dock().h(px(2.))).export(Region::Layout).is_err());
    assert!(page(dock().pt(px(50.))).export(Region::Layout).is_err());
    let base = page(dock().pt(px(8.)).pb(px(20.)))
        .export(Region::Layout)
        .unwrap();
    let mut changed = page(dock().pb(px(0.))).export(Region::Layout).unwrap();
    changed.inherit(&base, Region::Layout).unwrap();
    assert_eq!(
        changed
            .root
            .find(Slot::Dock)
            .unwrap()
            .paint
            .vertical_inset(),
        8
    );
}

#[test]
fn native_webview_panel_validates_both_appearances_without_an_installed_package() {
    use crate::{native, surface::*};
    let style = native::Style::new("desk", |data| {
        let url = if crate::is_dark() {
            "https://example.com/night"
        } else {
            "https://example.com/day"
        };
        native::region(data, "panels", "reader", panel().child(webview(url)))
    });
    for (dark, path) in [(false, "/day"), (true, "/night")] {
        let appearance = style.appearance(dark).unwrap();
        let [page] = appearance.panels["reader"].root.children.as_slice() else {
            panic!("the native panel must contain just the requested page");
        };
        assert_eq!(page.webview_url().unwrap().path(), path);
    }
    let invalid = native::Style::new("desk", |data| {
        native::region(
            data,
            "panels",
            "reader",
            panel().child(webview("file:///a")),
        )
    });
    assert!(invalid.appearance(false).is_err());
}

#[test]
fn panel_webview_exports_one_https_view_and_revalidates_untrusted_bundles() {
    use crate::{bundle::Bundle, surface::*};
    let page = "https://example.com/watch?id=2#player";
    let layout = panel()
        .size_full()
        .child(text("Now playing"))
        .child(stack().flex_row().child(webview(page).flex_1()))
        .export(Region::Panel)
        .unwrap();
    let bundle = Bundle {
        schema_version: 2,
        id: "media".into(),
        panels: [("viewer".into(), layout)].into(),
        ..Default::default()
    };
    let mut wire = serde_json::to_value(&bundle).unwrap();
    let parse = |v: &serde_json::Value| Bundle::parse(&serde_json::to_vec(v).unwrap(), "media");
    assert_eq!(parse(&wire).unwrap(), bundle);
    let path = "/panels/viewer/root/children/1/children/0";
    assert_eq!(wire.pointer(path).unwrap()["value"], page);
    for invalid in [
        "",
        "http://example.com",
        "https://localhost",
        "https://host.local",
        "https://lan.localhost.",
        "https://127.1/",
        "https://[::1]/",
        "https://2130706433",
        "https://private/",
        "file:///tmp/a",
        "data:text/html,hi",
        "javascript:void(0)",
        "puppyone://open",
        "https://good.org@other.com/",
        "https://u:p@example.com",
        "https://example.com/\n",
        "https://example.com\\@other.org",
        &format!("https://example.com/{}", "a".repeat(2048)),
    ] {
        assert!(
            panel()
                .child(webview(invalid))
                .export(Region::Panel)
                .is_err(),
            "{invalid}"
        );
        wire.pointer_mut(path).unwrap()["value"] = invalid.into();
        assert!(parse(&wire).is_err(), "{invalid}");
    }
    assert!(
        panel()
            .child(webview(page))
            .child(webview(page))
            .export(Region::Panel)
            .is_err()
    );
    assert!(
        panel()
            .child(toggle_details())
            .child(details().child(webview(page)))
            .export(Region::Panel)
            .is_err()
    );
    assert!(
        panel()
            .child(webview(page).child(text("x")))
            .export(Region::Panel)
            .is_err()
    );
    assert!(
        panel()
            .child(browser_viewport())
            .export(Region::Panel)
            .is_err()
    );
    for region in [
        Region::Launcher,
        Region::Layout,
        Region::Browser,
        Region::Terminal,
        Region::UserMessage,
    ] {
        assert!(panel().child(webview(page)).export(region).is_err());
    }
}

#[test]
fn state_and_geometry_contracts_reject_values_their_native_slots_cannot_render() {
    use crate::surface::*;
    use gpui_kit::{Styled, px, rgb};
    let color = rgb(0x345678);
    for (region, widget, hint) in [
        (
            Region::ComputerTile,
            computer_tile().child(computer_icon().rounded(px(6.))),
            "ComputerIcon",
        ),
        (
            Region::ComputerTile,
            computer_tile().gap(px(5.)).child(computer_icon()),
            "gap",
        ),
        (
            Region::FileCard,
            file_card().hover_bg(color).child(file_item_body()),
            "file_name",
        ),
        (
            Region::FileCard,
            file_card().selected_bg(color).child(file_item_body()),
            "file_name",
        ),
        (
            Region::ChatCard,
            chat_card().child(card_body().selected_text_color(color)),
            "ChatCard",
        ),
        (
            Region::ChatCard,
            chat_card().disabled_bg(color).child(card_body()),
            "ChatCard",
        ),
        (
            Region::ComputerTile,
            computer_tile()
                .selected_text_color(color)
                .child(computer_icon()),
            "ComputerTile",
        ),
        (
            Region::FileTree,
            file_tree_row()
                .child(tree_indent().h(px(16.)))
                .child(file_name()),
            "TreeIndent",
        ),
    ] {
        let error = widget.export(region).unwrap_err();
        assert!(error.contains(hint), "{region:?}: {error}");
    }
    assert!(
        file_card()
            .selected_bg(color)
            .hover_bg(color)
            .child(file_name())
            .export(Region::FileCard)
            .is_ok()
    );
    for c in [
        chat_card().child(card_body()),
        chat_card().child(chat_title()),
    ] {
        let layout = c
            .selected_text_color(color)
            .selected_bg(color)
            .hover_bg(color)
            .export(Region::ChatCard)
            .unwrap();
        let states = layout.root.states;
        assert_eq!(states.selected_text, Some(0x345678ff));
        assert_eq!(states.selected, states.selected_text);
        assert_eq!(states.hover, states.selected_text);
    }
}
