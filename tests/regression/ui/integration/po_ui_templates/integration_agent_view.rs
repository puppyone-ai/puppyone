//! The same public surface is available to the bundled source and a third-party draft.
use po_ui_templates::live::{self, Package};
use puppyone_ui::{Input, Kind, Overrides, Scene, Session, State, prelude::*};

fn input() -> Input {
    Input {
        sessions: vec![
            Session::new(7, "build", "alpha", State::Running),
            Session::new(8, "review", "beta", State::Waiting),
        ],
        active: Some(SessionId(7)),
        ..Default::default()
    }
}
#[test]
fn official_uses_replaceable_children_and_native_entities() {
    let data = input();
    let base = Scene::render(&data, Overrides::default());
    base.validate(&data).unwrap();
    assert!(base.root.has(&Kind::Sidebar));
    assert!(base.root.has(&Kind::Workbench));
    assert!(base.chat.has(&Kind::Stream));
    assert!(base.chat.has(&Kind::Composer));
    assert!(base.turn.has(&Kind::User));
    assert!(base.turn.has(&Kind::Assistant));
    let decorated = Scene::render(
        &data,
        Overrides {
            composer: |cx, id| div().rounded(px(22.)).child(official::composer(cx, id)),
            ..Default::default()
        },
    );
    decorated.validate(&data).unwrap();
    assert_ne!(base.chat, decorated.chat);
    assert_eq!(base.root, decorated.root);
    assert_eq!(base.turn, decorated.turn);
    assert_eq!(base, Scene::render(&data, Overrides::default()));
}
#[test]
fn invalid_or_duplicated_mount_and_forged_actions_never_reach_gpui() {
    let data = input();
    for root in [
        row()
            .child(Kind::Workbench.view())
            .child(Kind::Workbench.view()),
        row().child(Kind::Chat(SessionId(8)).view()),
        column().child(Kind::Stream.view()),
        div().on_click(Action::OpenChat(SessionId(99))),
        div().w(px(f32::NAN)),
        (0..40).fold(text("deep"), |v, _| div().child(v)),
        row().children((0..3000).map(|_| div())),
    ] {
        let mut bad = Scene::render(&data, Overrides::default());
        bad.root = root;
        assert!(bad.validate(&data).is_err());
    }
    let mut bad = Scene::render(&data, Overrides::default());
    bad.chat = div().child(Kind::Stream.view());
    assert!(bad.validate(&data).is_err());
    bad = Scene::render(&data, Overrides::default());
    bad.turn = column()
        .child(Kind::Assistant.view())
        .child(Kind::User.view());
    assert!(bad.validate(&data).is_err());
}
#[test]
fn sessions_are_read_only_and_action_is_bound_to_the_present_window() {
    let mut data = input();
    let scene = Scene::render(
        &data,
        Overrides {
            root: |cx| {
                column().children(
                    cx.sessions()
                        .filter(|s| s.is_running())
                        .map(|s| text(s.title()).on_click(cx.actions().open_chat(s.id()))),
                )
            },
            ..Default::default()
        },
    );
    scene.validate(&data).unwrap();
    assert_eq!(scene.root.children.len(), 1);
    assert_eq!(
        scene.root.children[0].action,
        Some(Action::OpenChat(SessionId(7)))
    );
    data.sessions.remove(0);
    data.active = None;
    assert!(scene.validate(&data).is_err());
}

fn template_worker() -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_puppyone-template"));
    // The worker clears its environment, so LLVM writes its default profile in the cwd.
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE")
        && let Some(dir) = std::path::Path::new(&profile).parent()
        && dir.is_absolute()
    {
        command.current_dir(dir);
    }
    command
}

#[test]
fn wasm_worker_fails_closed_without_imports_or_unbounded_resources() {
    for wat in [
        r#"(module (import "env" "host" (func)))"#,
        r#"(module (memory (export "memory") 8192))"#,
        r#"(module (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "render") (param i32 i32) (result i64) (loop br 0) unreachable))"#,
        r#"(module (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "render") (param i32 i32) (result i64) i64.const -1))"#,
    ] {
        let bytes = wat::parse_str(wat).unwrap();
        let start = std::time::Instant::now();
        assert!(live::evaluate(template_worker(), &bytes, &input()).is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}
#[test]
fn a_dynamic_package_binds_the_module_and_base_to_the_same_id() {
    let mut b: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../assets/ui-templates/official/workbench.json"
    ))
    .unwrap();
    b["id"] = "draft".into();
    let data = serde_json::json!({"schema_version":3,"id":"draft","light":b,"dark":b});
    let module = wat::parse_str("(module)").unwrap();
    let package = Package::wrap(&serde_json::to_vec(&data).unwrap(), "draft", &module).unwrap();
    assert!(Package::parse(&package, "other").is_err());
    let p = Package::parse(&package, "draft").unwrap();
    assert!(p.verify(&module).is_ok());
    assert!(p.verify(b"bad").is_err());
}

#[test]
fn all_bundled_compositions_pass_with_no_sessions_and_with_multiple_states() {
    for (name, root) in puppyone_ui::examples::roots() {
        for mut data in [input(), Input::default()] {
            for dark in [true, false] {
                data.dark = dark;
                let scene = Scene::render(
                    &data,
                    Overrides {
                        root,
                        ..Default::default()
                    },
                );
                scene
                    .validate(&data)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
                assert!(
                    scene.root.has(&Kind::Workbench)
                        || data.active.is_none()
                        || scene.root.has(&Kind::Chat(SessionId(7))),
                    "{name}"
                );
            }
        }
    }
}

#[test]
fn static_composer_has_its_own_width_and_is_rejected_on_other_regions() {
    use po_ui_templates::surface::*;
    let page = chat_page()
        .column_width(gpui_kit::px(640.))
        .composer_width(gpui_kit::px(920.))
        .child(task_bar())
        .child(status_region())
        .child(transcript_region())
        .child(dock());
    let page = page.export(Region::Layout).unwrap();
    assert_eq!(page.metrics.width, Some(640));
    assert_eq!(page.metrics.composer_width, Some(920));
    assert!(
        workbench()
            .composer_full_width()
            .child(pane_tree())
            .export(Region::Workbench)
            .is_err()
    );
}

#[test]
fn drawing_and_local_state_stay_inside_the_view_budget() {
    let data = input();
    let mut frame = Scene::render(
        &data,
        Overrides {
            root: |cx| {
                column()
                    .scroll_y()
                    .child(polyline([[0., 0.], [1., 1.]], 3., cx.theme().accent).h(px(20.)))
                    .child(text("Filter").on_click(cx.actions().toggle(1)))
                    .when(cx.toggled(1), |v| v.child(text("on")))
            },
            ..Default::default()
        },
    );
    frame.validate(&data).unwrap();
    frame.root = polyline([[0., 0.], [1., f32::NAN]], 2., rgb(0xffffff));
    assert!(frame.validate(&data).is_err());
    frame.root = polyline([[0., 0.]; 800], 2., rgb(0xffffff));
    assert!(frame.validate(&data).is_err());
    frame.root = div().on_click(Action::Toggle(65));
    assert!(frame.validate(&data).is_err());
}

#[test]
fn ambiguous_rust_entries_are_classified_outside_the_desktop() {
    let worker = || Ok(template_worker());
    let theme = std::path::Path::new("theme.rs");
    let mut registry = po_ui_templates::source::Registry::default();
    assert!(
        !registry
            .add_isolated(theme, b"pub fn theme(t:&mut Theme) {}", worker)
            .unwrap()
    );
    assert!(
        registry
            .add_isolated(
                theme,
                b"pub fn theme(cx:&Appearance)->Theme { todo!() }",
                worker
            )
            .unwrap()
    );
    assert!(registry.add_isolated(theme, b"broken", worker).is_err());
    assert!(registry.finish().unwrap().contains("entry_theme::theme"));
}

#[test]
fn headline_preserves_the_editorial_grid_and_groups_long_session_lists() {
    let root = puppyone_ui::examples::roots()
        .into_iter()
        .find(|(id, _)| *id == "headline")
        .unwrap()
        .1;
    for dark in [false, true] {
        let mut data = input();
        data.dark = dark;
        let page = Scene::render(
            &data,
            Overrides {
                root,
                ..Default::default()
            },
        );
        page.validate(&data).unwrap();
        assert_eq!(page.root.children[0].style.w, Some(330.));
        assert!(page.root.has(&Kind::Text("ALPHA".into())));
        assert!(page.root.has(&Kind::Text("BETA".into())));
        assert_eq!(
            page.root.style.bg,
            Some(rgb(if dark { 0x0e0e0e } else { 0xf3f1eb }))
        );
    }
}

#[test]
fn every_composition_handles_160_different_projects_in_a_narrow_window() {
    let data = Input {
        width: 520,
        height: 360,
        sessions: (1..=160)
            .map(|i| {
                Session::new(
                    i,
                    "长标题，不能压缩其他行",
                    &format!("project-{i}"),
                    State::Running,
                )
            })
            .collect(),
        active: Some(SessionId(160)),
        ..Default::default()
    };
    for (name, root) in puppyone_ui::examples::roots() {
        let scene = Scene::render(
            &data,
            Overrides {
                root,
                ..Default::default()
            },
        );
        scene
            .validate(&data)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn selected_ink_and_separate_steps_belong_to_their_own_surfaces() {
    use po_ui_templates::surface::*;
    let card = chat_card()
        .selected_bg(gpui_kit::rgb(0xffd83a))
        .selected_text_color(gpui_kit::rgb(0x111111))
        .child(agent_icon())
        .child(chat_title())
        .child(running_indicator())
        .child(unread_indicator())
        .export(Region::ChatCard)
        .unwrap();
    assert!(card.root.states.selected_text.is_some());
    let mut steps = activity()
        .show_steps()
        .child(activity_body())
        .export(Region::Activity)
        .unwrap();
    assert!(steps.metrics.show_steps);
    steps.root.states = card.root.states;
    assert!(steps.validate(Region::Activity).is_err());
    assert!(
        chat_card()
            .show_steps()
            .child(card_body())
            .export(Region::ChatCard)
            .is_err()
    );
}

#[test]
fn activity_templates_choose_real_kinds_and_default_independently() {
    use po_ui_templates::bundle::{Bundle, install_activity};
    fn view(cx: &Activity) -> View {
        match cx.kind() {
            ActivityKind::Timeline => row().child(cx.title()).child(cx.ribbon()),
            ActivityKind::Command => column()
                .child(
                    row()
                        .child(cx.icon())
                        .child(cx.summary())
                        .child(cx.duration()),
                )
                .child(cx.body()),
            ActivityKind::Edit if cx.status() == ActivityStatus::Failed => row()
                .child(cx.title().text_color(if cx.is_dark() {
                    rgb(0xffcccc)
                } else {
                    rgb(0x990000)
                }))
                .child(cx.diff_stats()),
            _ => cx.default_view(),
        }
    }
    for dark in [false, true] {
        let mut b = Bundle {
            schema_version: 2,
            id: "demo".into(),
            ..Default::default()
        };
        po_ui_templates::for_appearance(dark, || install_activity(&mut b, view)).unwrap();
        let bytes = serde_json::to_vec(&b).unwrap();
        let loaded = Bundle::parse(&bytes, "demo").unwrap();
        // The desktop does not rely on the author tool having run validation.
        let mut forged = serde_json::to_value(&b).unwrap();
        let first = forged["activity"][0].clone();
        forged["activity"].as_array_mut().unwrap().push(first);
        assert!(Bundle::parse(&serde_json::to_vec(&forged).unwrap(), "demo").is_err());
        let mut forged = serde_json::to_value(&b).unwrap();
        forged["activity"][0]["view"]["kind"] = serde_json::json!("Stream");
        assert!(Bundle::parse(&serde_json::to_vec(&forged).unwrap(), "demo").is_err());
        let layouts = loaded.activity.as_ref().unwrap();
        assert_eq!(layouts, b.activity.as_ref().unwrap());
        let cmd = layouts
            .get(ActivityKind::Command, ActivityStatus::Running)
            .unwrap();
        assert!(cmd.has(&Kind::ActivityPart(puppyone_ui::ActivityPart::Body)));
        assert!(std::ptr::eq(
            cmd,
            layouts
                .get(ActivityKind::Command, ActivityStatus::Completed)
                .unwrap()
        ));
        assert!(
            layouts
                .get(ActivityKind::Edit, ActivityStatus::Completed)
                .is_none()
        );
        let edit = layouts
            .get(ActivityKind::Edit, ActivityStatus::Failed)
            .unwrap();
        assert_eq!(
            edit.children[0].style.ink,
            Some(if dark { rgb(0xffcccc) } else { rgb(0x990000) })
        );
        assert!(
            layouts
                .get(ActivityKind::Timeline, ActivityStatus::Running)
                .is_some()
        );
        assert!(
            bytes.len() < 10000,
            "repeated identical trees should share storage"
        );
    }
    use po_ui_templates::surface::{Region, activity, activity_body};
    let mut legacy = Bundle::default();
    install_activity(&mut legacy, || activity().child(activity_body())).unwrap();
    assert!(legacy.activity.is_none());
    assert!(legacy.templates.contains_key(&Region::Activity));
}

#[test]
fn activity_templates_cannot_replace_interactions_or_mount_foreign_views() {
    use puppyone_ui::ActivityLayouts;
    let simple =
        ActivityLayouts::compile(false, |cx| row().child(cx.icon()).child(cx.summary())).unwrap();
    assert!(
        simple
            .get(ActivityKind::Command, ActivityStatus::Running)
            .is_some()
    );
    assert!(
        simple
            .get(ActivityKind::Timeline, ActivityStatus::Running)
            .is_none()
    );
    assert!(ActivityLayouts::compile(false, |_| row().child(text("pretend success"))).is_err());
    for invalid in [
        row().child(Kind::Stream.view()),
        row().child(Kind::ActivityPart(puppyone_ui::ActivityPart::Body).view()),
        row().on_click(Action::Toggle(0)),
        row().w(f32::NAN),
        column().children((0..60).map(|_| text("too many"))),
    ] {
        assert!(
            ActivityLayouts::compile(false, |cx| row().child(cx.title()).child(invalid.clone()))
                .is_err()
        );
    }
    assert!(
        ActivityLayouts::compile(false, |cx| row().child(cx.title()).child(cx.title())).is_err()
    );
    assert!(
        ActivityLayouts::compile(false, |cx| row().child(cx.title()).child(cx.ribbon())).is_err()
    );
    let data = input();
    let mut scene = Scene::render(&data, Overrides::default());
    scene
        .root
        .children
        .push(Kind::ActivityPart(puppyone_ui::ActivityPart::Title).view());
    assert!(scene.validate(&data).is_err());
}

#[test]
fn live_views_receive_the_same_named_roles_as_static_themes() {
    use puppyone_ui::Colors;
    assert_eq!(Colors::KEYS, po_theme::STYLE_KEYS);
    let data = Input {
        colors: Colors::from_fn(|key| if key == "text.muted" { 0x116699ff } else { 0 }),
        ..Input::default()
    };
    let restored: Input = serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
    let scene = Scene::render(
        &restored,
        Overrides {
            root: |cx| {
                assert_eq!(cx.colors().text_muted, 0x116699ff);
                puppyone_ui::official::root(cx)
            },
            ..Default::default()
        },
    );
    assert_eq!(scene.root, Scene::render(&data, Overrides::default()).root);
}

#[test]
fn worker_negotiates_the_palette_for_modules_that_reject_unknown_fields() {
    let mut data = input();
    data.colors.sidebar = 0x5173afff;
    let scene = Scene::render(&data, Overrides::default());
    let output = serde_json::to_vec(&scene).unwrap();
    let payload = output
        .iter()
        .map(|b| format!("\\{b:02x}"))
        .collect::<String>();
    for with_roles in [true, false] {
        let mut fields = serde_json::to_value(&data).unwrap();
        let marker = if with_roles {
            r#"(func (export "puppyone_colors_v1"))"#
        } else {
            fields.as_object_mut().unwrap().remove("colors");
            ""
        };
        let expected = serde_json::to_vec(&fields).unwrap().len();
        let module = wat::parse_str(format!(
            r#"(module
            (memory (export "memory") 2)
            {marker}
            (data (i32.const 65536) "{payload}")
            (func (export "alloc") (param i32) (result i32) i32.const 0)
            (func (export "render") (param i32 i32) (result i64)
                local.get 1 i32.const {expected} i32.ne if unreachable end
                i64.const {}))"#,
            (65536u64 << 32) | output.len() as u64
        ))
        .unwrap();
        assert_eq!(
            live::evaluate(template_worker(), &module, &data).unwrap(),
            scene
        );
    }
}

#[test]
fn window_panels_are_root_mounts_and_can_fill_any_grid_without_a_bench() {
    let data = input();
    let mut scene = Scene::render(
        &data,
        Overrides {
            root: |ui| {
                column()
                    .size_full()
                    .children([["clock", "feed"], ["tasks", "notes"]].map(|names| {
                        row()
                            .flex_1()
                            .children(names.map(|name| ui.panel(name).flex_1()))
                    }))
            },
            ..Default::default()
        },
    );
    scene.validate(&data).unwrap();
    assert!(!scene.root.has(&Kind::Workbench));
    assert!(
        scene
            .validate_with_panels(&data, |name| name != "feed")
            .unwrap_err()
            .contains("feed")
    );
    let panel = |id: &str| Kind::Panel(id.into()).view();
    scene.root = row().child(panel("video")).child(panel("video"));
    assert!(scene.validate(&data).is_err());
    for id in ["", "../video", "other/video", "https://example.com"] {
        scene.root = panel(id);
        assert!(scene.validate(&data).is_err(), "{id}");
    }
    scene.root = column().child(panel("video").resizable(px(320.)));
    scene.validate(&data).unwrap();
    scene.chat.children.push(panel("video"));
    assert!(scene.validate(&data).is_err());
}

#[test]
fn window_drag_regions_cannot_steal_input_from_actions_or_native_views() {
    let data = input();
    let mut scene = Scene::render(&data, Overrides::default());
    let button = || text("Switch").on_click(Action::WindowToggle(1));
    scene.root = row()
        .child(row().window_drag().child(text("Title")).flex_1())
        .child(button());
    scene.validate(&data).unwrap();

    for invalid in [
        button().window_drag(),
        row().window_drag().on_click(Action::WindowToggle(1)),
        row().window_drag().child(column().child(button())),
        row().window_drag().child(Kind::Workbench.view()),
        row().window_drag().child(column().scroll_y()),
        row().on_click(Action::Toggle(0)).child(div().window_drag()),
        row().window_drag().child(div().window_drag()),
    ] {
        scene.root = invalid;
        assert!(scene.validate(&data).is_err());
    }
    let mut scene = Scene::render(&data, Overrides::default());
    scene.chat.children.push(row().window_drag());
    assert!(scene.validate(&data).is_err());
}
