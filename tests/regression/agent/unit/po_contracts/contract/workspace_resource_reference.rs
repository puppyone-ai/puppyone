use super::*;
use core::prelude::v1::test;

#[test]
fn resource_references_round_trip() {
    let uri = create_workspace_resource_reference("folder-1", "docs/a b.md").unwrap();
    assert_eq!(uri, "puppyone-local://workspace/folder-1/docs/a%20b.md");
    let resource = parse_workspace_resource_reference(&uri).unwrap();
    assert_eq!(resource.folder_id, "folder-1");
    assert_eq!(resource.relative_path, "docs/a b.md");
    assert_eq!(
        parse_workspace_resource_reference("puppyone-local://workspace/f")
            .unwrap()
            .relative_path,
        "."
    );
    assert!(parse_workspace_resource_reference("puppyone-local://workspace/f/%2E%2E").is_err());
    assert_eq!(
        project_local_resource_path("/root/", "a/b").unwrap(),
        "/root/a/b"
    );
    assert!(project_local_resource_path("relative", "a").is_err());
}
