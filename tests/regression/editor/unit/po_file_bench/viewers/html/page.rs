use super::*;
use serde_json::json;

#[test]
fn only_a_page_naming_the_picker_asks_and_any_edit_asks_again() {
    assert!(requests_folder_access("await window.showDirectoryPicker()"));
    assert!(!requests_folder_access("showDirectoryPickerShim()"));
    assert!(!requests_folder_access("<p>No folder here</p>"));
    assert_ne!(digest("<p>a</p>"), digest("<p>b</p>"));
}

#[test]
fn a_page_keeps_only_plain_text_files_beside_itself() {
    for ok in ["notes.md", "Tasks.JSON", "data.csv", "a.yml"] {
        assert!(is_folder_file_name(ok), "{ok}");
    }
    for no in [
        "",
        ".hidden.md",
        "page.html",
        "script.js",
        "a/b.md",
        "a\\b.md",
        "c:d.md",
        "x",
    ] {
        assert!(!is_folder_file_name(no), "{no}");
    }
}

#[test]
fn links_resolve_against_the_pages_own_base_not_its_served_url() {
    assert_eq!(
        navigation_href("notes.md", None).as_deref(),
        Some("./notes.md")
    );
    assert_eq!(
        navigation_href("../a%20b.md", None).as_deref(),
        Some("../a b.md")
    );
    assert_eq!(
        navigation_href("/root.md", None).as_deref(),
        Some("/root.md")
    );
    assert_eq!(
        navigation_href("x.md", Some("docs/")).as_deref(),
        Some("./docs/x.md")
    );
    assert_eq!(
        navigation_href("x.html", Some("https://site.test/a/")).as_deref(),
        Some("https://site.test/a/x.html")
    );
    assert_eq!(
        navigation_href("//cdn.test/p", None).as_deref(),
        Some("https://cdn.test/p")
    );
    assert_eq!(
        navigation_href("mailto:a@b.test", None).as_deref(),
        Some("mailto:a@b.test")
    );
    assert_eq!(navigation_href("#top", None), None);
    assert_eq!(
        navigation_href("x.md", Some("puppyone-preview://local/")),
        None
    );
    assert_eq!(navigation_href("a%2Fb.md", None), None);
}

#[test]
fn the_scripts_keep_the_page_text_out_of_their_own() {
    let mut storage = serde_json::Map::new();
    storage.insert("k".into(), json!("</script><script>alert(1)"));
    let script = folder_script("Notes</script>", &storage);
    assert_eq!(script.matches("</script>").count(), 1);
    assert!(script.contains("showDirectoryPicker"));
    assert!(link_script(Some("puppyone-preview://local/a.html")).contains("'link'"));
    assert!(OFFLINE_HEADER.contains("connect-src 'none'"));
    assert!(OFFLINE_HEADER.ends_with("sandbox allow-scripts allow-forms allow-modals"));
}
