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

#[test]
fn directory_merges_within_one_computer_and_never_infers_an_adb_binding() {
    use crate::application::computers::{LocalMachine, MachineRegistry, parse_catalog};
    let (local, enrollment, peer, extra) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut book = AttachedDevices::default();
    let source = Source::Adb(Uuid::new_v4());
    let id = book
        .add("acct", "darwin", source, Kind::Tablet, "Pixel")
        .unwrap();
    let tablet = json!({"id":id, "kind":"tablet","adapter":"adb","name":"Pixel"});
    let mut registry = MachineRegistry::default();
    registry.observe_local(LocalMachine {
        device_id: Some(local),
        current: Some(enrollment.to_string()),
        ..Default::default()
    });
    registry.replace_devices(parse_catalog(&json!({"devices":[
        {"id":enrollment,"device_id":local,"name":"Mac","platform":"darwin","state":"active",
            "attachments":[tablet,tablet,{"id":extra,"kind":"phone","adapter":"adb","name":"Pixel"}]},
        {"id":peer,"name":"PC","platform":"windows","state":"active","online":false,
            "attachments":[{"id":id,"kind":"phone","adapter":"adb","name":"Pixel"}]}
    ]})).unwrap());
    book.reconcile(
        "acct",
        enrollment,
        registry
            .this_registration()
            .unwrap()
            .attachments
            .as_ref()
            .unwrap(),
    );
    assert_eq!(book.directory("acct", None).len(), 1);
    assert!(book.directory("", Some(&registry)).is_empty());
    assert!(book.directory("local", Some(&registry)).is_empty());
    let rows = book.directory("acct", Some(&registry));
    assert_eq!(rows.len(), 3);
    assert!(matches!(rows[0].origin, Origin::Local));
    assert_eq!(rows[0].item.kind, Kind::Tablet);
    assert!(matches!(rows[1].origin, Origin::Peer(host) if host.id == peer.to_string()));
    assert_eq!(rows[1].item.kind, Kind::Phone);
    assert!(matches!(rows[2].origin, Origin::LocalCatalog));
    assert_eq!(rows[2].item.id, AttachmentId(extra));
    assert_eq!(book.resolve("acct", AttachmentId(extra)), None);

    // The local removal is still pending. An old snapshot on the next launch
    // must not restore it, nor hide the peer's item with the same child ID.
    book.remove("acct", id);
    let restored: AttachedDevices = serde_json::from_value(json!(book)).unwrap();
    let rows = restored.directory("acct", Some(&registry));
    assert_eq!(rows.len(), 2);
    assert!(matches!(rows[0].origin, Origin::Peer(_)));
    assert_eq!(rows[0].item.id, id);
    assert_eq!(rows[1].item.id, AttachmentId(extra));
    assert_eq!(
        restored.pending("acct", enrollment)[0].action,
        Action::Remove
    );
}

#[test]
fn old_preferences_keep_private_bindings_and_reject_invalid_or_repurposed_handles() {
    let (id, binding, registration) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let profile = json!({"acct":[{"source":{"adb":binding},
        "item":{"adapter":"adb","id":id,"kind":"tablet","name":"Pixel"},
        "registration":null,"published":false,"removed":false}]});
    let mut book: AttachedDevices = serde_json::from_value(profile.clone()).unwrap();
    assert_eq!(json!(book), profile);
    let key = Source::Adb(binding);
    assert_eq!(book.resolve("acct", AttachmentId(id)), Some(key));
    assert_eq!(book.add("acct", "win32", key, Kind::Phone, "Pixel"), None);
    assert_eq!(
        book.add("acct", "win32", key, Kind::Tablet, "Renamed"),
        Some(AttachmentId(id))
    );
    book.reconcile("acct", registration, &[]);
    let changes = book.pending("acct", registration);
    assert_eq!(changes.len(), 1);
    assert!(!json!(changes).to_string().contains(&binding.to_string()));
    assert!(book.pending("acct", Uuid::new_v4()).is_empty());

    let mut invalid = profile;
    invalid["acct"][0]["source"]["adb"] = json!(Uuid::nil());
    let mut broken: AttachedDevices = serde_json::from_value(invalid).unwrap();
    broken.reconcile("acct", registration, &[]);
    assert!(broken.resolve("acct", AttachmentId(id)).is_none());
    assert!(broken.pending("acct", registration).is_empty());
    assert!(broken.directory("acct", None).is_empty());
}

#[test]
fn adapters_validate_kind_and_host_independently_of_the_viewer() {
    for platform in ["darwin", "win32", "linux"] {
        let mut book = AttachedDevices::default();
        assert!(
            book.add(
                "acct",
                platform,
                Source::AppleMirroring,
                Kind::Tablet,
                "iPad"
            )
            .is_none()
        );
        assert!(
            book.add(
                "acct",
                platform,
                Source::Adb(Uuid::nil()),
                Kind::Phone,
                "Phone"
            )
            .is_none()
        );
        for kind in [Kind::Tablet, Kind::Phone, Kind::Tablet] {
            assert!(
                book.add(
                    "acct",
                    platform,
                    Source::Adb(Uuid::new_v4()),
                    kind,
                    "Android"
                )
                .is_some()
            );
        }
        assert_eq!(book.list("acct").count(), 3);
    }
    assert!(!Adapter::Adb.supports("unknown", Kind::Phone));
}
