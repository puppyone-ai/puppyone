use super::*;
use serde_json::json;

#[test]
fn capacity_belongs_to_the_adapter_and_names_are_not_identity() {
    for platform in ["darwin", "win32"] {
        let mut book = AttachedDevices::default();
        let apple = book.add("a", platform, Source::AppleMirroring, Kind::Phone, "iPhone");
        assert_eq!(apple.is_some(), platform == "darwin");
        assert_eq!(
            book.add(
                "a",
                platform,
                Source::AppleMirroring,
                Kind::Phone,
                "Changed"
            ),
            apple
        );
        let one = Source::Adb(Uuid::new_v4());
        let two = Source::Adb(Uuid::new_v4());
        let first = book.add("a", platform, one, Kind::Phone, "Pixel").unwrap();
        let second = book.add("a", platform, two, Kind::Phone, "Pixel").unwrap();
        assert_ne!(first, second);
        assert_eq!(book.list("a").count(), 2 + usize::from(apple.is_some()));
        let mut restored: AttachedDevices = serde_json::from_value(json!(book)).unwrap();
        assert_eq!(
            restored.add("a", platform, one, Kind::Phone, "Pixel"),
            Some(first)
        );
        assert_eq!(restored.resolve("a", first), Some(one));
        assert_eq!(restored.resolve("b", first), None);
        restored.remove("a", first);
        assert_eq!(restored.resolve("a", first), None);
        assert_eq!(restored.resolve("a", second), Some(two));
        assert_eq!(restored.apple("a"), apple);
    }
}

#[test]
fn removal_during_a_lost_reply_survives_restart_and_never_retargets() {
    let mut book = AttachedDevices::default();
    let host = Uuid::new_v4();
    let apple = |book: &mut AttachedDevices| {
        book.add("a", "darwin", Source::AppleMirroring, Kind::Phone, "iPhone")
            .unwrap()
    };
    let old = apple(&mut book);
    book.reconcile("a", host, &[]);
    let add = book.pending("a", host).pop().unwrap();
    book.remove("a", old);
    let next = apple(&mut book);
    assert_ne!(old, next);
    book.reconcile("a", host, &[]);
    book.acknowledge("a", &add, false);
    let mut book: AttachedDevices = serde_json::from_value(json!(book)).unwrap();
    assert!(book.pending("b", host).is_empty());
    assert!(book.pending("a", Uuid::new_v4()).is_empty());
    let changes = book.pending("a", host);
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].action, Action::Remove);
    assert_eq!(changes[0].attachment.id, old);
    book.acknowledge("a", &changes[0], true);
    book.acknowledge("a", &changes[1], false);
    assert!(book.pending("a", host).is_empty());
    assert_eq!(book.apple("a"), Some(next));
}

#[test]
fn offline_catalog_keeps_the_parent_and_ignores_invalid_or_future_children() {
    let id = Uuid::new_v4();
    let host = Uuid::new_v4();
    let child = json!({"id":id, "adapter":"apple_mirroring", "name":"iPhone", "kind":"phone"});
    let value = json!({"devices":[{"id":host,"platform":"darwin","name":"Mac","online":false,
        "attachments":[child,child,{"kind":"future"},null]}, {"id":Uuid::new_v4(), "name":"Old"}]});
    let devices = crate::application::computers::parse_catalog(&value).unwrap();
    assert_eq!(devices.len(), 2);
    let children = devices[0].attachments.as_ref().unwrap();
    assert_eq!(children.len(), 1);
    assert!(devices[1].attachments.is_none());
    let mut book = AttachedDevices::default();
    book.reconcile("a", host, children);
    assert_eq!(book.apple("a"), Some(AttachmentId(id)));
    assert!(book.pending("a", host).is_empty());
}
