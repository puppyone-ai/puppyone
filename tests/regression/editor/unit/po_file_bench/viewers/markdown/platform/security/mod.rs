use super::*;
use core::prelude::v1::test;
use std::sync::Arc;

#[test]
fn scope_identity_derives_anonymous_or_document_scoped_keys() {
    assert_eq!(scope_identity(None), "workspace:anonymous");
    let doc_only = DocumentCapability {
        workspace: String::new(),
        document: PathBuf::from("notes/guide.md"),
        read: Arc::new(|_| None),
    };
    assert_eq!(scope_identity(Some(&doc_only)), "doc:notes/guide.md");
    assert!(local_root(Some(&doc_only)).is_none());
}
