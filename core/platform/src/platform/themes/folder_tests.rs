//! The Themes Folder against a real directory: theme files and their
//! problems, the `+` action, and CSS themes converted once.
use super::*;
use po_theme::{Appearance, Color, file::Problem};

fn fresh() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    (dir, path)
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn files(snapshot: &Snapshot) -> Vec<&str> {
    snapshot.installed.iter().map(|i| i.file.as_str()).collect()
}

/// `(source, message)` of every diagnostic.
fn reported(snapshot: &Snapshot) -> Vec<(&str, &Message)> {
    snapshot
        .diagnostics
        .iter()
        .map(|d| (d.source.as_str(), &d.message))
        .collect()
}

#[test]
fn the_folder_keeps_the_guide_once_and_the_schema_current() {
    let (_dir, data) = fresh();
    let folder = Folder::new(data.clone());
    let root = folder.ensure_root().unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("README.md")).unwrap(),
        GUIDE
    );
    assert_eq!(
        std::fs::read_to_string(root.join(SCHEMA_FILE)).unwrap(),
        schema_text()
    );
    // A deleted guide stays deleted; a stale schema is replaced.
    std::fs::remove_file(root.join("README.md")).unwrap();
    std::fs::write(root.join(SCHEMA_FILE), "{}").unwrap();
    folder.ensure_root().unwrap();
    assert!(!root.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(root.join(SCHEMA_FILE)).unwrap(),
        schema_text()
    );
    assert_eq!(
        folder.list().unwrap(),
        Snapshot::default(),
        "the schema is not a theme"
    );
}

#[test]
fn the_old_guide_is_replaced_but_a_readme_of_ones_own_is_not() {
    for (readme, replaced) in [("# PuppyOne Sub Themes\n\nold guide", true), ("# My notes\n", false)] {
        let (_dir, data) = fresh();
        write(&data.join("themes/README.md"), readme);
        Folder::new(data.clone()).ensure_root().unwrap();
        let now = std::fs::read_to_string(data.join("themes/README.md")).unwrap();
        assert_eq!(now == GUIDE, replaced, "{readme}");
    }
}

#[cfg(unix)]
#[test]
fn a_themes_folder_linked_out_of_the_data_folder_is_refused() {
    let (_dir, data) = fresh();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), data.join("themes")).unwrap();
    let error = Folder::new(data).list().unwrap_err();
    assert!(error.contains("inside the app"), "{error}");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn the_guides_example_is_a_theme_without_a_problem() {
    let example = GUIDE
        .split("```json\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .unwrap();
    let (family, problems) = theme_file::parse(example).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let registry = po_theme::Registry::with_installed(vec![family]);
    assert!(registry.problems("user.peach-ranch").is_empty());
}

#[test]
fn theme_files_list_in_folder_order_with_what_they_ignore() {
    let (_dir, data) = fresh();
    let root = data.join("themes");
    let theme = |id: &str, style: &str| {
        format!(
            r#"{{"id": "{id}", "name": "{id}", "themes": [{{"appearance": "light", "style": {style}}}]}}"#
        )
    };
    write(
        &root.join("peach.json"),
        &theme(
            "user.peach",
            r##"{"accent": "#ff8800", "accnt": "#000000"}"##,
        ),
    );
    write(&root.join("paper/theme.json"), &theme("user.paper", "{}"));
    write(&root.join("zest.json"), &theme("user.peach", "{}"));
    write(&root.join("warm.json"), &theme("default.warm", "{}"));
    write(&root.join("broken.json"), "{ not json");
    write(&root.join("notes.txt"), "not a theme");
    let snapshot = Folder::new(data).list().unwrap();
    assert_eq!(files(&snapshot), ["paper/theme.json", "peach.json"]);
    let peach = &snapshot.installed[1].family;
    assert_eq!(peach.theme(Appearance::Light).unwrap().style.len(), 1);
    let messages = reported(&snapshot);
    assert_eq!(messages.len(), 4, "{messages:?}");
    assert!(
        matches!(messages[0], ("broken.json", Message::Theme(d)) if matches!(d.problem, Problem::NotJson(_)))
    );
    assert!(matches!(
        messages[1],
        ("peach.json", Message::Theme(d)) if d.path == "themes[0].style.accnt" && d.problem == Problem::UnknownKey
    ));
    assert!(matches!(messages[2], ("warm.json", Message::BuiltinId(id)) if id == "default.warm"));
    assert!(matches!(messages[3], ("zest.json", Message::DuplicateId(id)) if id == "user.peach"));
}

#[test]
fn new_themes_are_numbered_and_read_without_a_problem() {
    let (_dir, data) = fresh();
    let folder = Folder::new(data.clone());
    let first = folder.create().unwrap();
    let second = folder.create().unwrap();
    assert_eq!(first.id, "user.custom-theme");
    assert!(first.path.ends_with("themes/custom-theme.json"));
    assert_eq!(second.id, "user.custom-theme-2");
    let snapshot = folder.list().unwrap();
    assert!(
        snapshot.diagnostics.is_empty(),
        "{:?}",
        snapshot.diagnostics
    );
    assert_eq!(
        files(&snapshot),
        ["custom-theme-2.json", "custom-theme.json"]
    );
    let family = &snapshot.installed[1].family;
    assert_eq!(family.name, "Custom Theme");
    for appearance in [Appearance::Light, Appearance::Dark] {
        let theme = family.theme(appearance).unwrap();
        assert_eq!(theme.inherits.as_deref(), Some(po_theme::NEUTRAL));
        assert!(!theme.style.is_empty() && !theme.markdown.is_empty());
    }
    let text = std::fs::read_to_string(&first.path).unwrap();
    assert!(
        text.starts_with("{\n  \"$schema\": \"./theme.schema.json\""),
        "{text}"
    );
}

/// A dual-mode CSS theme of the previous format.
const FOREST_CSS: &str = "@puppyone-theme { id: com.example.forest; name: Forest; version: 1.0.0;
  author: Example Studio; modes: light dark; }
@puppyone application {
  .theme-root { --po-canvas: #f4f8f5; --po-accent: #2f6f52; }
  .dark .theme-root { --po-canvas: #102019; --po-accent: #70b899; }
}
@puppyone markdown {
  :root { --po-md-content-color: #27352f; --po-md-link-color: var(--po-accent); }
  .dark .theme-root { --po-md-content-color: #d4e2dc; }
}
@puppyone csv {
  .theme-root { --po-csv-surface-color: #27352f; }
  .dark .theme-root { --po-csv-surface-color: #d4e2dc; }
}";

#[test]
fn css_themes_are_converted_once_and_kept_aside() {
    let (_dir, data) = fresh();
    let root = data.join("themes");
    write(&root.join("forest.css"), FOREST_CSS);
    write(
        &root.join("paper/theme.css"),
        &FOREST_CSS.replace("com.example.forest", "com.example.paper"),
    );
    write(
        &root.join("broken.css"),
        "@puppyone-theme { id: x; }\n@puppyone nonsense {",
    );
    let folder = Folder::new(data);
    let snapshot = folder.list().unwrap();
    assert_eq!(files(&snapshot), ["forest.json", "paper.json"]);
    let messages = reported(&snapshot);
    assert!(
        matches!(messages[0], ("broken.css", Message::NotConverted(_))),
        "{messages:?}"
    );
    assert!(matches!(messages[1], ("forest.css", Message::Converted(f)) if f == "forest.json"));
    assert!(matches!(messages[2], ("paper", Message::Converted(f)) if f == "paper.json"));
    assert_eq!(messages.len(), 3);
    // The CSS is kept, out of the folder's way; the broken one stays.
    assert!(root.join("css-backup/forest.css").is_file());
    assert!(root.join("css-backup/paper/theme.css").is_file());
    assert!(root.join("broken.css").is_file() && !root.join("forest.css").exists());
    // Same id, same colours, both modes; a formula is left to the rules.
    let forest = &snapshot.installed[0].family;
    assert_eq!(
        (forest.id.as_str(), forest.author.as_deref()),
        ("com.example.forest", Some("Example Studio"))
    );
    let registry = po_theme::Registry::with_installed(vec![forest.clone()]);
    let light = registry.resolve("com.example.forest", Appearance::Light).0;
    let dark = registry.resolve("com.example.forest", Appearance::Dark).0;
    assert_eq!(light.style.accent, Color::parse_hex("#2f6f52").unwrap());
    assert_eq!(dark.style.canvas, Color::parse_hex("#102019").unwrap());
    assert_eq!(
        light.markdown.content_color,
        Color::parse_hex("#27352f").unwrap()
    );
    assert_eq!(light.markdown.link_color, light.style.accent);
    assert_eq!(
        dark.table.surface_color,
        Color::parse_hex("#d4e2dc").unwrap()
    );
    let text = std::fs::read_to_string(root.join("forest.json")).unwrap();
    assert!(text.contains("\"$schema\": \"./theme.schema.json\""));
    // Nothing left to convert the next time.
    let again = folder.list().unwrap();
    assert_eq!(files(&again), ["forest.json", "paper.json"]);
    assert!(matches!(
        reported(&again)[..],
        [("broken.css", Message::NotConverted(_))]
    ));
}

#[test]
fn a_css_theme_whose_json_name_is_taken_stays_where_it_is() {
    let (_dir, data) = fresh();
    let root = data.join("themes");
    write(&root.join("forest.css"), FOREST_CSS);
    write(
        &root.join("forest.json"),
        r#"{"id": "user.mine", "name": "Mine", "themes": [{"appearance": "dark"}]}"#,
    );
    let snapshot = Folder::new(data).list().unwrap();
    assert_eq!(files(&snapshot), ["forest.json"]);
    assert!(
        matches!(reported(&snapshot)[..], [("forest.css", Message::NameTaken(f))] if f == "forest.json")
    );
    assert!(root.join("forest.css").is_file());
    assert!(!root.join(CSS_BACKUP).exists());
}
