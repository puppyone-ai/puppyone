use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn the_context_map_lists_the_workspace_and_drives_the_pane_menu(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("notes")).unwrap();
    std::fs::write(dir.path().join("plan.md"), "# Plan").unwrap();
    let workspace = Workspace::open(dir.path()).unwrap();
    let nodes = workspace.list(Path::new("")).unwrap();
    let mut listed: Vec<_> = nodes
        .iter()
        .map(|n| super::super::workspace_port::data_node(&workspace, n))
        .collect();
    listed.sort_by_key(|n| n["path"].as_str().unwrap_or_default().to_owned());
    assert_eq!(listed[0]["type"], "folder");
    assert_eq!(listed[1]["type"], "markdown");
    assert_eq!(listed[1]["source"], "local");
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = StructuredView {
            kind: "context-map",
            name: "overview.contextmap".into(),
            workspace: Some(workspace.clone()),
            text: "{}".into(),
            enabled: true,
            dark: false,
            ready: true,
            generation: 1,
            history: false,
            pane: Vec::new(),
            revision: 0,
            _watch: None,
            frame: None,
            _inbox: None,
        };
        view.show(cx);
        view
    });
    let items: Vec<PaneWire> = serde_json::from_str(
            r#"[{"kind":"segmented","id":"context-map-layout","label":"Layout","value":"radial",
                 "options":[{"id":"radial","label":"Radial"},{"id":"canvas","label":"Canvas"}]},
                {"kind":"toggle","id":"context-map-filter-one-way-links","label":"One-way","checked":true}]"#,
        )
        .unwrap();
    view.update(cx, |v, cx| {
        v.ready = true;
        v.receive(Inbound::Pane { items }, cx);
        let entries = v.pane_entries();
        let segmented = entries.segmented.unwrap();
        assert_eq!(segmented.value, "radial");
        assert_eq!(segmented.options[1].icon, "context-map-canvas");
        assert_eq!(entries.items[0].kind, ItemKind::Toggle(true));
        // Chosen in the menu, shown at once.
        v.pane_segment("canvas", cx);
        v.pane_item("context-map-filter-one-way-links", cx);
        let entries = v.pane_entries();
        assert_eq!(entries.segmented.unwrap().value, "canvas");
        assert_eq!(entries.items[0].kind, ItemKind::Toggle(false));
    });
}
