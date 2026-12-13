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
    fs::write(&dock, "use puppyone_ui::prelude::*; pub fn view(cx:&Ui, id:SessionId)->View {div().p(px(7.)).child(official::composer(cx,id))}").unwrap();
    export().unwrap().unwrap();
    let catalog = scan(w.output().parent().unwrap(), &Catalog::default());
    let program = catalog.bundles[ID].skin.program.as_ref().unwrap();
    let input = po_ui_templates::ui::Input::default();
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
    let receipt = src.parent().unwrap().join("presets/receipt/main.rs");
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
}
