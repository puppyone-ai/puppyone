use super::*;
use serde_json::json;

#[test]
fn the_folder_answers_inside_itself_and_refuses_a_stale_write() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    std::fs::create_dir(&site).unwrap();
    std::fs::write(site.join("tasks.md"), "- a\n").unwrap();
    std::fs::write(site.join("page.html"), "<p>").unwrap();
    std::fs::write(dir.path().join("secret.md"), "x").unwrap();
    let workspace = Workspace::open(dir.path()).unwrap();
    let mut folder = Folder::new(workspace, "site".into());
    let listed = folder.handle(&json!({ "op": "list" })).unwrap();
    let names: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].clone())
        .collect();
    assert_eq!(names, [json!("tasks.md")], "no pages, nothing above");
    let read = folder
        .handle(&json!({ "op": "read", "name": "tasks.md" }))
        .unwrap();
    assert_eq!(read["content"], "- a\n");
    assert_eq!(
        folder
            .handle(&json!({ "op": "read", "name": "../secret.md" }))
            .unwrap_err()
            .name,
        "NotAllowedError"
    );
    // Someone else edits it after the page read it: the page's write fails.
    std::fs::write(site.join("tasks.md"), "- b\n").unwrap();
    let stale = folder.handle(&json!({ "op": "write", "name": "tasks.md", "content": "- c\n" }));
    assert_eq!(stale.unwrap_err().name, "InvalidStateError");
    assert_eq!(
        std::fs::read_to_string(site.join("tasks.md")).unwrap(),
        "- b\n"
    );
    folder
        .handle(&json!({ "op": "read", "name": "tasks.md" }))
        .unwrap();
    folder
        .handle(&json!({ "op": "write", "name": "tasks.md", "content": "- c\r\n" }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(site.join("tasks.md")).unwrap(),
        "- c\n"
    );
    // New files are created empty, then written.
    folder
        .handle(&json!({ "op": "create", "name": "log.txt" }))
        .unwrap();
    assert_eq!(std::fs::read_to_string(site.join("log.txt")).unwrap(), "");
    folder
        .handle(&json!({ "op": "write", "name": "log.txt", "content": "one\n" }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(site.join("log.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        folder
            .handle(&json!({ "op": "stat", "name": "none.md" }))
            .unwrap_err()
            .name,
        "NotFoundError"
    );
    assert_eq!(
        folder.handle(&json!({ "op": "delete" })).unwrap_err().name,
        "NotSupportedError"
    );
}
