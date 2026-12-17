//! Real Rust build, the macOS compiler sandbox, and a separate Wasm worker.
//! Set PO_TEMPLATE_WORKER to the companion puppyone-template binary.
use super::{
    ID,
    integration_tests::{folder, scan},
};
use crate::features::ui_templates::Catalog;
use std::{fs, sync::atomic::AtomicBool};

#[test]
fn embedded_kit_round_trips_sparse_live_and_broken_drafts() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    let src = w.prepare().unwrap();
    let cancel = AtomicBool::new(false);
    let export = || w.build(w.signature().unwrap(), &cancel);
    let manifest = w.output().join("manifest.json");
    export().unwrap().unwrap();
    let empty = fs::read(&manifest).unwrap();
    // A single activity file can style one kind without enabling a live program.
    let activity = src.join("chat/activity.rs");
    fs::write(
        &activity,
        r#"use puppyone_ui::prelude::*;
pub fn view(cx: &Activity) -> View {
    if cx.kind() == ActivityKind::Command {
        row().child(cx.icon()).child(cx.summary()).child(cx.duration())
    } else { cx.default_view() }
}"#,
    )
    .unwrap();
    export().unwrap().unwrap();
    let good = fs::read(&manifest).unwrap();
    let catalog = scan(w.output().parent().unwrap(), &Catalog::default());
    let skin = &catalog.bundles[ID].skin;
    assert!(skin.program.is_none());
    use po_ui_templates::ui::{ActivityKind, ActivityStatus};
    let layouts = skin.activity.as_ref().unwrap();
    assert!(
        layouts
            .get(ActivityKind::Command, ActivityStatus::Running)
            .is_some()
    );
    assert!(
        layouts
            .get(ActivityKind::Read, ActivityStatus::Running)
            .is_none()
    );
    fs::write(&activity, "use puppyone_ui::prelude::*; pub fn view(cx:&Activity)->View {row().child(cx.title()).child(cx.title())}").unwrap();
    assert!(export().is_err());
    assert_eq!(good, fs::read(&manifest).unwrap());
    fs::remove_file(activity).unwrap();
    // The leanest draft can replace just the dock without defining a root.
    let dock = src.join("chat/composer.rs");
    fs::write(&dock, "use puppyone_ui::prelude::*; pub fn view(cx:&Ui, id:SessionId)->View {div().bg(cx.colors().text_muted).p(px(7.)).child(official::composer(cx,id))}").unwrap();
    export().unwrap().unwrap();
    let catalog = scan(w.output().parent().unwrap(), &Catalog::default());
    let program = catalog.bundles[ID].skin.program.as_ref().unwrap();
    let mut input = po_ui_templates::ui::Input::default();
    input.colors.text_muted = 0x2877ccff;
    let scene = po_ui_templates::live::evaluate(
        super::super::scene::worker().unwrap(),
        &program.module,
        &input,
    )
    .unwrap();
    let official = po_ui_templates::ui::Scene::render(&input, Default::default());
    assert_eq!(scene.root, official.root);
    assert_ne!(scene.chat, official.chat);
    assert_eq!(scene.turn, official.turn);
    fs::remove_file(dock).unwrap();
    let receipt = src.parent().unwrap().join("receipt/main.rs");
    fs::copy(receipt, src.join("main.rs")).unwrap();
    export().unwrap().unwrap();
    let last = fs::read(&manifest).unwrap();
    assert_ne!(empty, last);
    let catalog = scan(w.output().parent().unwrap(), &Catalog::default());
    assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
    assert!(catalog.bundles[ID].skin.program.is_some());
    fs::write(src.join("main.rs"), "invalid rust").unwrap();
    assert!(export().is_err());
    assert_eq!(last, fs::read(&manifest).unwrap());
    fs::write(
        src.join("main.rs"),
        "use puppyone_ui::prelude::*; pub fn view(_: &Ui)->View {loop{}}",
    )
    .unwrap();
    assert!(export().is_err());
    assert_eq!(last, fs::read(&manifest).unwrap());
    fs::remove_file(src.join("main.rs")).unwrap();
    export().unwrap().unwrap();
    assert_eq!(empty, fs::read(&manifest).unwrap());

    // A transparent portrait is transported through the public exporter,
    // including the nested assets directory and both appearance snapshots.
    fs::create_dir_all(src.join("assets/images")).unwrap();
    let picture = src.join("assets/images/face.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([100, 80, 60, 127]))
        .save(&picture)
        .unwrap();
    fs::write(
        src.join("agent_bench/launcher.rs"),
        r#"
        use po_ui_templates::surface::*;
        pub fn view() -> Widget {
            launcher().child(portrait("assets/images/face.png"))
                .child(speech_bubble("Welcome")).child(launcher_body())
        }
    "#,
    )
    .unwrap();
    let candidate = w.preview(w.signature().unwrap(), &cancel).unwrap().unwrap();
    assert_eq!(empty, fs::read(&manifest).unwrap());
    w.apply(&candidate, &cancel).unwrap();
    let now = scan(w.output().parent().unwrap(), &Catalog::default());
    assert!(now.errors.is_empty(), "{:?}", now.errors);
    let installed = &now.bundles[ID];
    for skin in [&installed.skin, &installed.dark.as_ref().unwrap().1] {
        assert_eq!(skin.art["assets/images"].bytes, fs::read(&picture).unwrap());
    }
    // Rebuild the same default source shipped to a user, including both
    // native regions and the portable root. No repo paths enter the SDK.
    let mut base = w.clone();
    base.id = "default".into();
    base.prepare().unwrap();
    let draft = base
        .preview(base.signature().unwrap(), &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(draft.catalog.packages["default"].len(), 5);
    let public = &draft.catalog.bundles["default"];
    let fallback = crate::features::ui_templates::official();
    for (dark, skin) in [
        (false, &public.skin),
        (true, &public.dark.as_ref().unwrap().1),
    ] {
        assert_eq!(skin.layouts, fallback.layouts);
        assert_eq!(skin.activity, fallback.activity);
        let program = skin.program.as_ref().unwrap();
        for (width, sidebar, drawer) in
            [(900, true, false), (1280, false, false), (1480, true, true)]
        {
            let input = po_ui_templates::ui::Input {
                dark,
                width,
                sidebar,
                drawer,
                ..Default::default()
            };
            let actual = po_ui_templates::live::evaluate(
                super::super::scene::worker().unwrap(),
                &program.module,
                &input,
            )
            .unwrap();
            assert_eq!(
                actual,
                po_ui_templates::ui::Scene::render(&input, Default::default())
            );
        }
    }
    base.apply(&draft, &cancel).unwrap();
}
